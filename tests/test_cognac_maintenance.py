#!/usr/bin/env python3
"""The Cognac Launcher's tools, storage and diagnostics (launcher/cognac/backend/maintenance.py).

    python -I tests/test_cognac_maintenance.py

Everything runs on small trees in the temp folder with a settings folder of its own and can_run False (or a core
whose spawn only records): nothing is started, nothing of the user's settings, saves, caches or logs is read or
written, nothing goes to the internet. The other backend modules are stand-ins written here.

Covered: the manifest is parsed and the newest one is picked; the quick check finds missing and wrong-size files, the
full check wrong hashes, and a full check is cancelled; the fast damaged-file walk finds what core.damaged_cache_files
finds; a log's tail is cleaned of ANSI codes and long lines are cut; the diagnostics report names neither the user nor
the game folder; the clean-ups keep the newest five logs and measure folders and never the kept/ folder; captures by
age; the data folder is split by kind; a reset keeps the run history; everything destructive is refused while a game
runs; with can_run False nothing is spawned and the answers say what would have run.

The Shader Center's part (SC-L6): the cache's clean-up and quarantine are refused while a preparation works in the
cache (a <cache>/pipelines/warm.lock written here naming this test's own pid, a lock held open, the runner's
-PrepareOnly start or a play start at its shader stages, a Shader Center job), as is a second preparation from the
tools page, and a preparation that begins during a clean-up stops it between items; a lock left by an ended warm is
not held, and a lock held open names no pid unless that pid lives (nor one past a DWORD); the clean-up plan never
lists the book, the lists, static-samplers.txt, the ledgers or the lock; host-pipelines.bin, .meta.json, .names and
.bak move together, in a clean-up and in the quarantine, stay together when one of them cannot be moved, and a
library that could not be put back whole is reported split, with where its files are.

With a Cognac package active (a made-up one in the temp folder): the folders, logs, cache, libraries and sizes are the
package's own, its cache is counted and never judged or cleaned, the build card names the package and the sources, a
build is runtime-src\\build-city.ps1 (previewed, or a stand-in), and the other project's commands are refused with the
page to go to.
"""
from __future__ import annotations

import hashlib
import json
import glob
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


def _load(name: str, path: str):
    import importlib.util
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = sys.modules.get("cognac_common") or _load("cognac_common", os.path.join(BACKEND, "common.py"))
m = common.load_by_path("cognac_maintenance", os.path.join(BACKEND, "maintenance.py"))
ApiError = common.ApiError


class CoreView:
    """The real core with some of its folders and its process functions replaced (tests never touch the user's)."""

    def __init__(self, real, **override):
        self._real = real
        self.__dict__.update(override)

    def __getattr__(self, name):
        return getattr(self._real, name)


def write(path: str, data: bytes = b"", mtime: float | None = None) -> str:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)
    if mtime is not None:
        os.utime(path, (mtime, mtime))
    return path


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac-maint-")
        self.repo = os.path.join(self.tmp, "repo")
        self.local = os.path.join(self.tmp, "local")
        self.spawned: list = []
        real = common.load_core()
        self.core = CoreView(
            real,
            logs_dir=lambda: os.path.join(self.local, "Leonida", "logs"),
            captures_dir=lambda: os.path.join(self.local, "Leonida", "captures"),
            local_data_dir=lambda: self.local,
            screenshot_dirs=lambda repo=None: [os.path.join(self.repo, "d3d12", "target", "diag", "screenshots"),
                                               os.path.join(self.local, "Leonida", "captures")],
            game_running=lambda *a, **k: False,
            spawn=lambda command, cwd: self.spawned.append(command) or (_ for _ in ()).throw(
                AssertionError("spawn called")),
        )
        os.makedirs(os.path.join(self.repo, "game"))
        self.ctx = self.make_ctx(can_run=False)

    def make_ctx(self, can_run: bool):
        ctx = common.Context(repo=self.repo, settings_dir=os.path.join(self.tmp, "settings"), can_run=can_run,
                             core=self.core)
        return ctx

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def manifest(self, files: dict, version: str = "9.9.9") -> str:
        data = {"title": "Test package", "version": version, "expected_exe": "game_scarlett_master.exe",
                "files": {name: {"size": len(body), "sha256": hashlib.sha256(body).hexdigest()}
                          for name, body in files.items()}}
        path = os.path.join(self.repo, "game", f"xbox-{version}.json")
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            json.dump(data, f)
        return path

    def game(self, files: dict) -> str:
        folder = os.path.join(self.tmp, "game")
        for name, body in files.items():
            write(os.path.join(folder, *name.split("/")), body)
        self.ctx.update_settings(game_dir=folder)
        return folder


class FakeProgress:
    """A job's progress for calling a job's function directly; cancelled after `limit` checks."""

    def __init__(self, limit: int | None = None):
        self.limit = limit
        self.calls = 0
        self.texts: list = []

    @property
    def cancelled(self) -> bool:
        return self.limit is not None and self.calls >= self.limit

    def check(self):
        self.calls += 1
        if self.limit is not None and self.calls > self.limit:
            raise common.JobCancelled()

    def __call__(self, done=None, total=None, text=None):
        self.check()
        if text:
            self.texts.append(text)


FILES = {"Catalog000.bin": b"catalog" * 10, "game_scarlett_master.exe": b"MZ-not-really",
         "data/ttdb/a.ttpf": b"ttpf-a" * 50, "data/b.bin": b"b" * 300}


class ManifestTests(Base):
    def test_newest_manifest_is_parsed(self):
        self.manifest({"old.bin": b"x"}, version="1.0.0")
        self.manifest(FILES, version="1.10.0")
        self.manifest({"mid.bin": b"y"}, version="1.9.0")
        found = m.manifest(self.ctx)
        self.assertEqual(found["version"], "1.10.0")
        self.assertEqual(len(found["files"]), 4)
        self.assertEqual(found["bytes"], sum(len(body) for body in FILES.values()))
        summary = m.manifest_summary(self.ctx)
        self.assertTrue(summary["ok"])
        self.assertEqual(summary["file"], "xbox-1.10.0.json")

    def test_bad_entries_are_refused(self):
        for files in ({"../escape.bin": {"size": 1, "sha256": "0" * 64}},
                      {"C:/abs.bin": {"size": 1, "sha256": "0" * 64}},
                      {"a\\b.bin": {"size": 1, "sha256": "0" * 64}},
                      {"ok.bin": {"size": -1, "sha256": "0" * 64}},
                      {"ok.bin": {"size": 1, "sha256": "zz"}}):
            with self.assertRaises(ApiError):
                m.parse_manifest({"files": files}, "test")

    @unittest.skipIf(not glob.glob(os.path.join(REPO, "game", "xbox-*.json")), "the package manifest is in the full Leonida Continued checkout only")
    def test_the_real_manifest_reads(self):
        paths = m.manifest_paths(REPO)
        self.assertTrue(paths, "game/xbox-*.json is in the repository")
        parsed = m.parse_manifest(common.read_json_file(paths[-1], None), "real")
        self.assertGreater(len(parsed["files"]), 50)


class VerifyTests(Base):
    def setUp(self):
        super().setUp()
        self.manifest(FILES)
        broken = dict(FILES)
        broken["Catalog000.bin"] = b"CATALOG" * 10          # same size, other bytes: only SHA-256 tells
        del broken["data/b.bin"]                            # missing
        broken["data/ttdb/a.ttpf"] = b"short"               # wrong size
        self.folder = self.game(broken)

    def test_quick_check_names_missing_and_wrong_size(self):
        result = m.verify(self.ctx, "quick", FakeProgress(), game=self.folder)
        self.assertEqual(result["counts"], {"missing": 1, "wrong_size": 1, "wrong_hash": 0, "unreadable": 0})
        self.assertEqual([item["name"] for item in result["missing"]], ["data/b.bin"])
        self.assertEqual(result["wrong_size"][0]["name"], "data/ttdb/a.ttpf")
        self.assertEqual(result["wrong_size"][0]["actual"], 5)
        self.assertEqual(result["ok"], 2)
        self.assertIn("from your copy of the game", result["text"])
        self.assertNotIn("скача", result["text"].lower())

    def test_full_check_finds_the_changed_bytes(self):
        result = m.verify(self.ctx, "full", FakeProgress(), game=self.folder)
        self.assertEqual([item["name"] for item in result["wrong_hash"]], ["Catalog000.bin"])
        self.assertEqual(result["problems"], 3)
        self.assertEqual(result["bytes_hashed"], len(FILES["Catalog000.bin"]) + len(FILES["game_scarlett_master.exe"]))

    def test_a_clean_copy_passes(self):
        folder = self.game(FILES)
        result = m.verify(self.ctx, "full", FakeProgress(), game=folder)
        self.assertEqual(result["problems"], 0)
        self.assertIn("Everything matches", result["text"])

    def test_full_check_stops_when_cancelled(self):
        with self.assertRaises(common.JobCancelled):
            m.verify(self.ctx, "full", FakeProgress(limit=6), game=self.folder)

    def test_full_check_job_is_cancelled_and_saves_nothing(self):
        gate = threading.Event()
        original = m.sha256_of

        def held(path, on_bytes=None, check=None, chunk=None):
            gate.wait(5)
            return original(path, on_bytes, check, 1)

        m.sha256_of = held
        try:
            answer = m.start_verify(self.ctx, {"mode": "full"})
            self.ctx.jobs.cancel(answer["job"])
            gate.set()
            job = self.ctx.jobs.wait(answer["job"], 10)
        finally:
            m.sha256_of = original
        self.assertEqual(job["state"], "cancelled")
        self.assertIsNone(self.ctx.read_json("maintenance", {}).get("verify"))

    def test_quick_check_job_keeps_its_result(self):
        answer = m.start_verify(self.ctx, {"mode": "quick"})
        job = self.ctx.jobs.wait(answer["job"], 10)
        self.assertEqual(job["state"], "done", job)
        self.assertEqual(self.ctx.read_json("maintenance", {})["verify"]["problems"], 2)
        self.assertEqual(m.state(self.ctx)["verify"]["problems"], 2)

    def test_no_game_folder_is_said(self):
        self.ctx.update_settings(game_dir="")
        with self.assertRaises(ApiError) as caught:
            m.start_verify(self.ctx, {"mode": "quick"})
        self.assertIn("The game folder is not selected", caught.exception.message)


class CacheTests(Base):
    def tree(self, now: float) -> str:
        folder = os.path.join(self.tmp, "settings", "data", "cache-2")
        write(os.path.join(folder, "shaders", "a.spv"), b"x" * 10, now - 7200)
        write(os.path.join(folder, "shaders", "empty-old.spv"), b"", now - 120)          # empty, old: broken
        write(os.path.join(folder, "shaders", "empty-new.spv"), b"", now - 10)           # empty, new: not yet
        write(os.path.join(folder, "pipelines", "lib.tmp"), b"part", now - 7200)         # leftover, old: broken
        write(os.path.join(folder, "pipelines", "lib.tmp-123-4"), b"", now - 7200)       # leftover, old: broken
        write(os.path.join(folder, "pipelines", "lib.new"), b"x", now - 600)             # leftover, new: not yet
        write(os.path.join(folder, "pipelines", "deep", "x", "y.bin"), b"", now - 3600)  # empty, deep: broken
        write(os.path.join(folder, "images", "img.dds"), b"i" * 33, now - 100)
        write(os.path.join(folder, "loose.txt"), b"z", now - 100)
        return folder

    def test_fast_walk_finds_what_the_core_finds(self):
        now = time.time()
        folder = self.tree(now)
        fast = m.damaged_fast(folder, now)
        core = sorted(self.core.damaged_cache_files(folder, now))
        self.assertEqual(fast, core)
        self.assertEqual(len(fast), 4)

    def test_scan_counts_the_parts(self):
        now = time.time()
        folder = self.tree(now)
        scan = m.cache_scan(folder, now)
        self.assertEqual(scan["parts"]["shaders"], {"bytes": 10, "files": 3})
        self.assertEqual(scan["parts"]["images"]["bytes"], 33)
        self.assertEqual(scan["parts"]["other"]["files"], 1)
        self.assertEqual(len(scan["damaged"]), 4)
        self.assertEqual(scan["files"], 9)

    def test_quarantine_moves_only_what_is_still_broken(self):
        ctx = self.make_ctx(can_run=True)
        now = time.time()
        self.tree(now)
        answer = m.start_cache_scan(ctx, {})
        public = ctx.jobs.wait(answer["job"], 10)["result"]
        self.assertEqual(public["damaged_count"], 4)
        self.assertTrue(all("path" not in item for item in public["damaged"]), "no paths go to the page")
        with self.assertRaises(ApiError):
            m.start_quarantine(ctx, {"scan": "not-the-scan", "confirm": True})
        with self.assertRaises(ApiError) as caught:     # the page's confirmation is part of the request
            m.start_quarantine(ctx, {"scan": public["id"]})
        self.assertEqual(caught.exception.status, 400)
        answer = m.start_quarantine(ctx, {"scan": public["id"], "confirm": True})
        done = ctx.jobs.wait(answer["job"], 10)
        self.assertEqual(done["result"]["moved"], 4)
        target = done["result"]["target"]
        self.assertTrue(os.path.isfile(os.path.join(target, "pipelines", "lib.tmp")))
        self.assertTrue(os.path.isfile(os.path.join(self.tmp, "settings", "data", "cache-2", "shaders", "a.spv")))
        self.assertEqual(self.spawned, [])


class LogTests(Base):
    def test_tail_strips_colour_and_cuts_long_lines(self):
        logs = self.core.logs_dir()
        long_line = "x" * 5000
        text = ("\x1b[2m2026-12-01T00:00:00Z\x1b[0m \x1b[32m INFO\x1b[0m first\r\n"
                + "\x1b]0;title\x07second\x07 line\n" + long_line + "\n"
                + "2026-12-01T00:00:01Z \x1b[31mERROR\x1b[0m leonida: the card hung 0x887A0006\n"
                + "2026-12-01T00:00:02Z  WARN leonida_gpu::object: method not implemented\n")
        write(os.path.join(logs, "play-1201-000000.log"), text.encode("utf-8"))
        tail = m.tail_lines(os.path.join(logs, "play-1201-000000.log"), 10)
        self.assertNotIn("\x1b", "".join(tail["lines"]))
        self.assertNotIn("\x07", "".join(tail["lines"]))
        self.assertEqual(tail["lines"][0], "2026-12-01T00:00:00Z  INFO first")
        self.assertEqual(tail["lines"][1], "second line")
        self.assertEqual(len(tail["lines"][2]), m.LINE_CHARS)
        self.assertTrue(tail["lines"][2].endswith("\u2026"))
        self.assertIn("0x887A0006", m.log_last_error(tail["lines"]))
        answer = m.logs_tail(self.ctx, {"id": "play-1201-000000.log", "lines": "2"})
        self.assertEqual(len(answer["lines"]), 2)
        self.assertTrue(answer["partial"])
        with self.assertRaises(ApiError):
            m.logs_tail(self.ctx, {"id": "..\\..\\secret.log"})

    def test_list_names_logs_and_their_runs(self):
        logs = self.core.logs_dir()
        path = write(os.path.join(logs, "play-1202-010101.log"), b"a\n", time.time() - 10)
        write(os.path.join(logs, "kept", "play-1101-010101.log"), b"b\n", time.time() - 1000)
        write(os.path.join(logs, "notes.txt"), b"not a log")
        self.ctx.write_json("runs", [{"when": 1, "verdict": "ok", "log_path": path,
                                      "scene": {"frames": 100, "fps_average": 21.4, "fps_1_percent_low": 7.5}}])
        listed = m.logs_list(self.ctx, {})
        self.assertEqual([row["id"] for row in listed["logs"]], ["play-1202-010101.log", "kept/play-1101-010101.log"])
        self.assertEqual(listed["logs"][0]["run"]["fps"], 21.4)
        self.assertNotIn("path", listed["logs"][0])


class ReportTests(Base):
    def test_report_names_neither_the_user_nor_the_game_folder(self):
        home = "C:\\Users\\TestUserXyz"
        game = home + "\\Games\\Package Copy"
        data = home + "\\AppData\\Local\\Leonida\\d3d12"
        self.ctx.update_settings(game_dir=game, data_dir=data)
        self.ctx.modules["config"] = types.SimpleNamespace(
            play_command=lambda ctx, prepare_only=False: [
                "powershell", "-File", "C:\\Users\\TestUserXyz\\src\\scripts\\play-d3d12.ps1", "-Game", game,
                "-Data", data, "-SeriesS", "-Dlss", "quality"],
            describe=lambda ctx: {"console": "series-s", "profile_id": "performance",
                                  "profile_name": 'Performance', "upscaler": "dlss-quality",
                                  "output": [1920, 1080], "render": [1280, 720], "fps_cap": 30, "sharpen": 0.4,
                                  "title_graphics": "performance", "anisotropy": 16, "ray_tracing": False,
                                  "fullscreen": True, "warnings": []})
        self.ctx.write_json("runs", [{"when": 1764600000, "verdict": "ok", "profile_name": 'Performance',
                                      "scene": {"frames": 3335, "fps_average": 21.4, "fps_1_percent_low": 7.5},
                                      "log_path": "C:\\Users\\TestUserXyz\\AppData\\Local\\Leonida\\logs\\x.log",
                                      "error_line": "the log's last error: C:\\Users\\Other.Person\\x failed"}])
        self.ctx.log("the log's last error: open C:\\Users\\TestUserXyz\\Desktop\\a.txt failed")
        # The hardware module's warnings: the one that lists the programs running on this PC stays out of a report.
        self.ctx.modules["hardware"] = types.SimpleNamespace(
            facts=lambda ctx: None,
            warnings=lambda ctx, console="series-s": [
                "Little free committable memory (RAM + page file): 20.2 GB, the game needs about 27 GB.",
                "What can be closed: the most memory now is used by SecretProgram.exe 3.2 GB."])
        facts = {"cpu": "AMD Ryzen 7 5700X 8-Core Processor", "cores": 8, "threads": 16, "ram_gb": 31.9,
                 "commit_limit_gb": 63.9, "page_auto": False, "vram_gb": 12.0,
                 "page_files": [{"path": "C:\\pagefile.sys", "gb": 32.0}],
                 "gpus": [{"name": "NVIDIA GeForce RTX 3060", "driver": "32.0.15.9174"}],
                 "drives": [{"drive": "C:", "free_gb": 21.0, "gb": 465.0}]}
        text = m.diagnostics_report(self.ctx, home=home, facts=facts)
        self.assertNotIn("TestUserXyz", text)
        self.assertNotIn("Other.Person", text)
        self.assertNotIn("Package Copy", text)
        self.assertIn('<game folder>', text)
        self.assertIn('<data folder>', text)
        self.assertNotIn("Leonida\\d3d12", text)
        self.assertIn("Little free committable memory", text)
        self.assertNotIn("SecretProgram", text)
        self.assertNotIn('What can be closed', text)
        self.assertIn("RTX 3060", text)
        self.assertIn("591.74", text)
        self.assertIn("21.4 FPS", text)
        self.assertIn('Performance', text)

    def test_a_data_folder_outside_the_home_is_named_too(self):
        # On a PC short of room on C: the data and mods folders are likely elsewhere, where "~" does not reach.
        self.ctx.update_settings(game_dir="E:\\Games\\Copy", data_dir="E:\\LeonidaData", mods_dir="E:\\MyMods")
        self.ctx.modules["config"] = types.SimpleNamespace(
            play_command=lambda ctx, prepare_only=False: [
                "powershell", "-File", "play-d3d12.ps1", "-Game", "E:\\Games\\Copy", "-Data", "E:\\LeonidaData",
                "-MoreText", "LEONIDA_MODS=E:\\MyMods"],
            describe=lambda ctx: {"console": "series-s", "warnings": []})
        text = m.diagnostics_report(self.ctx, home="C:\\Users\\Nobody", facts={})
        for private in ("E:\\Games\\Copy", "E:\\LeonidaData", "E:\\MyMods", self.ctx.settings_dir):
            self.assertNotIn(private, text)
        for label in ('<game folder>', '<data folder>', '<mods folder>'):
            self.assertIn(label, text)

    def test_redact_other_users_and_slashes(self):
        text = m.redact("a C:/Users/Bob/x and c:\\users\\bob\\y and D:\\Game\\z", "C:\\Users\\Bob",
                        [("D:\\Game", '<game folder>')])
        self.assertEqual(text, "a ~/x and ~\\y and <game folder>\\z")
        self.assertIn('<user>', m.redact("C:\\Users\\Someone\\file", "C:\\Users\\Bob", []))


class CleanupTests(Base):
    def logs(self) -> str:
        folder = self.core.logs_dir()
        now = time.time()
        for i in range(8):
            write(os.path.join(folder, f"play-1201-0000{i}.log"), b"x" * (i + 1), now - 1000 + i)
        for i in range(7):
            path = os.path.join(folder, f"measure-1201-0000{i}")
            write(os.path.join(path, "samples.csv"), b"y" * 10)
            os.utime(path, (now - 1000 + i, now - 1000 + i))
        write(os.path.join(folder, "kept", "play-0101-000000.log"), b"keep me", now - 99999)
        return folder

    def test_logs_keep_the_newest_five(self):
        folder = self.logs()
        _folder, items = m.plan_items(self.ctx, "logs", 30)
        names = sorted(item["name"].rstrip("\\/") for item in items)
        self.assertEqual(names, ["measure-1201-00000", "measure-1201-00001",
                                 "play-1201-00000.log", "play-1201-00001.log", "play-1201-00002.log"])
        plan = m.cleanup_plan(self.ctx, {"kind": "logs"})
        self.assertEqual(plan["count"], 5)
        self.assertTrue(all("path" not in item for item in plan["items"]))
        with self.assertRaises(ApiError):
            m.run_cleanup(self.ctx, {"plan": plan["plan"]})          # not confirmed
        answer = m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})
        job = self.ctx.jobs.wait(answer["job"], 10)
        self.assertEqual(job["state"], "done", job)
        left = sorted(os.listdir(folder))
        self.assertEqual(left, ["kept"] + [f"measure-1201-0000{i}" for i in range(2, 7)]
                         + [f"play-1201-0000{i}.log" for i in range(3, 8)])
        self.assertTrue(os.path.isfile(os.path.join(folder, "kept", "play-0101-000000.log")))
        with self.assertRaises(ApiError):
            m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})   # a plan is carried out once

    def test_captures_by_age(self):
        folder = self.core.captures_dir()
        now = time.time()
        write(os.path.join(folder, "old.png"), b"o", now - 40 * 86400)
        write(os.path.join(folder, "sub", "older.png"), b"oo", now - 400 * 86400)
        write(os.path.join(folder, "new.png"), b"n", now - 86400)
        _f, items = m.plan_items(self.ctx, "captures", 30, now)
        self.assertEqual(sorted(item["name"] for item in items), ["old.png", os.path.join("sub", "older.png")])
        _f, items = m.plan_items(self.ctx, "captures", 365, now)
        self.assertEqual([item["name"] for item in items], [os.path.join("sub", "older.png")])

    def test_shader_cache_plan_is_the_cache_and_costs_are_named(self):
        cache = os.path.join(self.tmp, "settings", "data", "cache-2")
        write(os.path.join(cache, "shaders", "a.spv"), b"s" * 100)
        write(os.path.join(cache, "pipelines", "p.bin"), b"p" * 50)
        # The lists of what the game draws with are not the cache: they stay (only a run writes them again).
        for kept in ("known-pipelines.bin", "known-shaders.bin", "early-pipelines.txt", "slow-pipelines.txt"):
            write(os.path.join(cache, "pipelines", kept), b"k" * 7)
        plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
        self.assertEqual(plan["bytes"], 150)
        self.assertEqual((plan["folders"], plan["files"]), (1, 1))
        self.assertEqual(sorted(item["name"] for item in plan["items"]),
                         [os.path.join("pipelines", "p.bin"), "shaders" + os.sep])
        self.assertIn("9 minutes", plan["cost"])

    def test_clearing_the_shader_cache_keeps_the_lists_and_sets_the_rest_aside(self):
        data = os.path.join(self.tmp, "settings", "data")
        cache = os.path.join(data, "cache-2")
        write(os.path.join(cache, "shaders", "a.spv"), b"s" * 100)
        write(os.path.join(cache, "pipelines", "host-pipelines.bin"), b"h" * 50)
        kept = ("known-pipelines.bin", "known-shaders.bin", "early-pipelines.txt")
        for name in kept:
            write(os.path.join(cache, "pipelines", name), b"k")
        plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
        answer = m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})
        self.assertEqual(self.ctx.jobs.wait(answer["job"], 10)["state"], "done")
        self.assertFalse(os.path.exists(os.path.join(cache, "shaders")))
        self.assertFalse(os.path.exists(os.path.join(cache, "pipelines", "host-pipelines.bin")))
        for name in kept:
            self.assertTrue(os.path.isfile(os.path.join(cache, "pipelines", name)), name)
        quarantine = os.path.join(data, "cache-quarantine")
        aside = [name for name in os.listdir(quarantine) if name.startswith("shader-cache-")]
        self.assertEqual(len(aside), 1)
        self.assertTrue(os.path.isfile(os.path.join(quarantine, aside[0], "shaders", "a.spv")))
        self.assertTrue(os.path.isfile(os.path.join(quarantine, aside[0], "pipelines", "host-pipelines.bin")))

    def test_saves_are_not_a_kind(self):
        with self.assertRaises(ApiError):
            m.cleanup_plan(self.ctx, {"kind": "saves"})

    @unittest.skipUnless(os.name == "nt", "NTFS junctions are Windows'")
    def test_a_junction_is_never_gone_through(self):
        import _winapi
        outside = os.path.join(self.tmp, "outside")
        write(os.path.join(outside, "a.txt"), b"keep")
        write(os.path.join(outside, "sub", "b.txt"), b"keep too")
        quarantine = os.path.join(self.tmp, "settings", "data", "cache-quarantine")
        write(os.path.join(quarantine, "20261201-000000", "pipelines", "lib.tmp"), b"x" * 10)
        nested = os.path.join(quarantine, "20261201-000000", "elsewhere")
        _winapi.CreateJunction(outside, os.path.join(quarantine, "junc"))
        _winapi.CreateJunction(outside, nested)
        self.assertFalse(os.path.islink(os.path.join(quarantine, "junc")), "islink does not see a junction")
        _folder, items = m.plan_items(self.ctx, "quarantine", 30)
        self.assertEqual([item["name"].rstrip("\\/") for item in items], ["20261201-000000"],
                         "the junction itself is not listed")
        self.assertEqual(items[0]["bytes"], 10, "what a nested junction points at is not counted")
        self.assertFalse(m._under(os.path.join(quarantine, "junc", "a.txt"), quarantine),
                         "a path through a junction is not inside the folder")
        plan = m.cleanup_plan(self.ctx, {"kind": "quarantine"})
        answer = m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})
        job = self.ctx.jobs.wait(answer["job"], 10)
        self.assertEqual(job["state"], "done", job)
        self.assertEqual(job["result"]["failed"], 0, job)
        self.assertTrue(os.path.isfile(os.path.join(outside, "a.txt")))
        self.assertTrue(os.path.isfile(os.path.join(outside, "sub", "b.txt")))
        self.assertFalse(os.path.lexists(os.path.join(quarantine, "20261201-000000")))
        # A junction as the thing itself is taken away as a link, and its target stays.
        freed, failed = m._remove(os.path.join(quarantine, "junc"))
        self.assertEqual((freed, failed), (0, 0))
        self.assertFalse(os.path.lexists(os.path.join(quarantine, "junc")))
        self.assertTrue(os.path.isfile(os.path.join(outside, "sub", "b.txt")))


class DlssPlanTests(Base):
    def test_streamline_only_for_a_card_with_frame_generation(self):
        for card_fg, streamline in ((False, False), (True, True), (None, True)):
            self.ctx.modules["config"] = types.SimpleNamespace(dlss_frame_generation_card=lambda ctx, v=card_fg: v)
            plan = m.dlss_plan(self.ctx)
            self.assertEqual(plan["streamline"], streamline, card_fg)
            self.assertEqual(plan["about_mb"], 70 if streamline else 60)
            if common.WINDOWS:
                command = m.action_command(self.ctx, "get-dlss")
                self.assertEqual(command[-1] == "-NoStreamline", not streamline, command)
        self.assertIn("plan", m.dlss_files(self.ctx))


class StorageTests(Base):
    def test_data_folder_is_split_by_kind_and_game_size_is_cached(self):
        data = os.path.join(self.tmp, "settings", "data")
        write(os.path.join(data, "cache-2", "shaders", "a"), b"c" * 100)
        write(os.path.join(data, "data", "7952987A", "saves", "u", "s", "0"), b"s" * 20)
        write(os.path.join(data, "data", "7952987A", "temp", "t"), b"t" * 7)
        write(os.path.join(data, "save-backups", "b.zip"), b"b" * 30)
        write(os.path.join(data, "cache-quarantine", "20261201", "x"), b"q" * 5)
        self.game({"a.bin": b"g" * 1000})
        first = m.storage_scan(self.ctx, False, FakeProgress())
        kinds = {kind["id"]: kind["bytes"] for kind in first["kinds"]}
        self.assertEqual(kinds["cache"], 100)
        self.assertEqual(kinds["saves"], 20)
        self.assertEqual(kinds["save_backups"], 30)
        self.assertEqual(kinds["quarantine"], 5)
        self.assertEqual(kinds["data_other"], 7)
        self.assertEqual(kinds["game"], 1000)
        self.assertFalse(first["folders"]["game"]["cached"])
        second = m.storage_scan(self.ctx, False, FakeProgress())
        self.assertTrue(second["folders"]["game"]["cached"])
        info = m.storage_info(self.ctx, {})
        self.assertTrue(info["disks"])
        self.assertIn("game", {row["id"] for row in info["folders"]})

    def test_open_knows_only_its_folders(self):
        os.makedirs(self.core.logs_dir())
        self.assertEqual(m.open_thing(self.ctx, {"what": "logs"})["preview"], True)
        for what in ("C:\\Windows", "..", "nothing"):
            with self.assertRaises(ApiError):
                m.open_thing(self.ctx, {"what": what})


class GuardTests(Base):
    def running_runner(self):
        return types.SimpleNamespace(is_running=lambda: True, routes=lambda ctx: {})

    def test_destructive_things_are_refused_while_a_game_runs(self):
        ctx = self.make_ctx(can_run=True)
        ctx.modules["runner"] = self.running_runner()
        self.manifest(FILES)
        folder = os.path.join(self.tmp, "game")
        os.makedirs(folder)
        ctx.update_settings(game_dir=folder)
        ctx.write_json("profiles", {"a": 1})
        cache = os.path.join(self.tmp, "settings", "data", "cache-2")
        write(os.path.join(cache, "shaders", "a.spv"), b"s")
        plan = m.cleanup_plan(ctx, {"kind": "shader-cache"})
        calls = [
            lambda: m.start_verify(ctx, {"mode": "full"}),
            lambda: m.run_cleanup(ctx, {"plan": plan["plan"], "confirm": True}),
            lambda: m.reset_settings(ctx, {"confirm": True}),
            lambda: m.run_action(ctx, {"action": "build", "confirm": True}),
            lambda: m.run_action(ctx, {"action": "get-dlss", "confirm": True}),
        ]
        for call in calls:
            with self.assertRaises(ApiError) as caught:
                call()
            self.assertEqual(caught.exception.status, 409, caught.exception.message)
        state = m._st(ctx)
        state.scan = {"id": "s1", "folder": cache, "damaged": [{"path": "x", "rel": "x", "why": "w", "bytes": 0}]}
        with self.assertRaises(ApiError) as caught:
            m.start_quarantine(ctx, {"scan": "s1", "confirm": True})
        self.assertEqual(caught.exception.status, 409)
        self.assertEqual(self.spawned, [])
        self.assertTrue(os.path.isfile(os.path.join(cache, "shaders", "a.spv")))
        self.assertTrue(os.path.isfile(os.path.join(self.tmp, "settings", "profiles.json")))
        # The quick check only reads names and sizes: allowed.
        answer = m.start_verify(ctx, {"mode": "quick"})
        self.assertEqual(ctx.jobs.wait(answer["job"], 10)["state"], "done")

    def test_preview_spawns_nothing(self):
        self.ctx.modules["config"] = types.SimpleNamespace(
            play_command=lambda ctx, prepare_only=False: ["powershell", "-File", "play-d3d12.ps1", "-Game", "G"]
            + (["-PrepareOnly"] if prepare_only else []),
            describe=lambda ctx: {})
        real_subprocess = m.subprocess

        class NoProcesses:
            def __getattr__(self, name):
                if name in ("run", "Popen", "call", "check_call", "check_output"):
                    raise AssertionError(f"subprocess.{name} in preview")
                return getattr(real_subprocess, name)

        write(m.build_script(self.ctx), b"# the build script of a Leonida checkout\n")
        write(os.path.join(self.repo, "runtime-src", "build-city.ps1"), b"# Cognac's build script\n")
        write(os.path.join(self.repo, "runtime-src", "Cargo.toml"), b"[workspace]\n")
        m.subprocess = NoProcesses()
        try:
            for action in m.SPAWNING:
                answer = m.run_action(self.ctx, {"action": action, "confirm": True})
                self.assertTrue(answer["preview"], action)
                self.assertTrue(answer["would_run"], action)
            dry = m.run_action(self.ctx, {"action": "dry-run"})
            self.assertEqual(dry["would_run"][-1], "-DryRun")
            prepare = m.run_action(self.ctx, {"action": "prepare"})
            self.assertEqual(prepare["would_run"][-1], "-PrepareOnly")
            if os.path.isfile(m.shortcut_paths()["target"]) and common.WINDOWS:
                self.assertTrue(m.make_shortcut(self.ctx, {})["preview"])
        finally:
            m.subprocess = real_subprocess
        self.assertEqual(self.spawned, [])
        self.assertEqual([job for job in self.ctx.jobs.list() if job["name"] in m.SPAWNING], [])

    def test_prepare_goes_to_the_runner_when_it_is_there(self):
        asked = []
        self.ctx.modules["runner"] = types.SimpleNamespace(
            is_running=lambda: False,
            routes=lambda ctx: {("POST", "/api/runner/play"): lambda body: asked.append(body) or {"started": True}})
        answer = m.run_action(self.ctx, {"action": "prepare"})
        self.assertEqual(asked, [{"prepare_only": True}])
        self.assertEqual(answer["delegated"], "runner")

    def test_unconfirmed_commands_are_refused(self):
        for action in (*m.BUILDS, "get-dlss"):
            with self.assertRaises(ApiError):
                m.run_action(self.ctx, {"action": action})

    def test_no_build_without_a_leonida_checkout(self):
        """The launcher's own folder (no runtime chosen, or one that is not a Leonida checkout) has no build script:
        the build is refused with the reason, nothing is run (powershell -File of a missing script ended 0xFFFD0000)."""
        ctx = self.make_ctx(can_run=True)
        self.assertFalse(m.can_build(ctx))
        for action in ("build", "build-play"):
            with self.subTest(action=action):
                with self.assertRaises(ApiError) as caught:
                    m.run_action(ctx, {"action": action, "confirm": True})
                self.assertEqual(caught.exception.status, 409)
                self.assertIn("Leonida checkout", caught.exception.message)
        self.assertEqual(self.spawned, [])
        write(m.build_script(ctx), b"# the build script of a Leonida checkout\n")
        self.assertTrue(m.can_build(ctx))
        if common.WINDOWS:
            self.assertEqual(m.action_command(ctx, "build-play")[-2:], ["-Profile", "play"])


class OutputTests(unittest.TestCase):
    def test_a_command_s_output_in_the_oem_code_page(self):
        """Windows PowerShell's own messages reach a redirected output in the OEM code page (cp866 on a Russian
        Windows): they are read so, not shown as replacement characters."""
        text = "(C) Корпорация Майкрософт (Microsoft Corporation). Все права защищены."
        self.assertEqual(common.decode_line(text.encode("cp866") + b"\r\n", "cp866"), text)
        self.assertEqual(common.decode_line(text.encode("utf-8") + b"\n", "cp866"), text, "UTF-8 first")


class ResetTests(Base):
    def test_reset_backs_up_and_keeps_the_history(self):
        for name in ("profiles", "controls", "appearance", "runs", "maintenance", "config-runs", "runner-last-good"):
            self.ctx.write_json(name, {"name": name})
        preview = m.reset_preview(self.ctx, {})
        self.assertEqual(preview["files"], ["appearance.json", "controls.json", "profiles.json"])
        answer = m.reset_settings(self.ctx, {"confirm": True})
        self.assertEqual(sorted(answer["removed"]), ["appearance.json", "controls.json", "profiles.json"])
        self.assertTrue(os.path.isfile(os.path.join(answer["backup"], "profiles.json")))
        left = sorted(os.listdir(self.ctx.settings_dir))
        self.assertIn("runs.json", left)
        self.assertIn("config-runs.json", left)
        self.assertIn("runner-last-good.json", left)
        self.assertEqual(sorted(preview["kept"]), ["config-runs.json", "runner-last-good.json", "runs.json"])
        self.assertIn("launcher.json", left)
        self.assertNotIn("profiles.json", left)

    def test_title_graphics_goes_through_config(self):
        asked = []
        self.ctx.modules["config"] = types.SimpleNamespace(
            set_option=lambda ctx, option, value, confirmed=False: asked.append((option, value)) or {"profile": "custom"})
        answer = m.reset_title_graphics(self.ctx, {"confirm": True})
        self.assertTrue(answer["done"])
        self.assertTrue(answer["custom"])
        self.assertEqual(asked, [("title_graphics", "original")])
        routed = []
        self.ctx.modules["config"] = types.SimpleNamespace(
            routes=lambda ctx: {("POST", "/api/config/option"): lambda body: routed.append(body) or {"profile": "rtx3060"}})
        self.assertFalse(m.reset_title_graphics(self.ctx, {"confirm": True})["custom"])
        self.assertEqual(routed, [{"id": "title_graphics", "value": "original"}])
        with self.assertRaises(ApiError):
            m.reset_title_graphics(self.ctx, {})


class ShaderCenterBase(Base):
    """A shader cache under the test's own data folder, with the runtime's files the Shader Center plan names."""

    # The black-picture plan's F2 and the Shader Center plan (SC-L6): records only runs and warms write.
    KEPT = ("known-pipelines.bin", "known-shaders.bin", "early-pipelines.txt", "slow-pipelines.txt", "warm-bad.txt",
            "static-samplers.txt", "used-pipelines.tsv", "warm-times.tsv")
    LIBRARY = ("host-pipelines.bin", "host-pipelines.meta.json", "host-pipelines.names")

    def setUp(self):
        super().setUp()
        self.data = os.path.join(self.tmp, "settings", "data")
        self.cache = os.path.join(self.data, "cache-2")
        self.pipelines = os.path.join(self.cache, "pipelines")

    def lock(self, data: bytes) -> str:
        return write(os.path.join(self.pipelines, "warm.lock"), data)

    def library(self, stem: str = "host-pipelines", mtime: float | None = None) -> list[str]:
        made = [write(os.path.join(self.pipelines, stem + ".bin"), b"L" * 64, mtime),
                write(os.path.join(self.pipelines, stem + ".meta.json"), b'{"v": 1, "bytes": 64}', mtime),
                write(os.path.join(self.pipelines, stem + ".names"), b"n" * 32, mtime)]
        return made

    def assert_preparing(self, call, exact: bool = False) -> common.ApiError:
        with self.assertRaises(ApiError) as caught:
            call()
        self.assertEqual(caught.exception.status, 409, caught.exception.message)
        if exact:
            self.assertEqual(caught.exception.message, m.PREPARING)
        else:
            self.assertTrue(caught.exception.message.startswith(m.PREPARING), caught.exception.message)
        return caught.exception

    def aside(self) -> str:
        quarantine = os.path.join(self.data, "cache-quarantine")
        found = [name for name in os.listdir(quarantine) if name.startswith("shader-cache-")]
        self.assertEqual(len(found), 1, found)
        return os.path.join(quarantine, found[0])


class PreparationGuardTests(ShaderCenterBase):
    def test_a_held_lock_refuses_the_clean_up_and_the_quarantine(self):
        write(os.path.join(self.cache, "shaders", "a.spv"), b"s" * 10)
        library = self.library()
        self.lock(str(os.getpid()).encode("ascii"))     # the fixture lock: this test's own pid, alive
        self.assertEqual(m.warm_lock(self.cache)["pid"], os.getpid())
        busy = m.cache_busy(self.ctx, {})
        self.assertTrue(busy["busy"])
        self.assertEqual((busy["source"], busy["pid"]), ("lock", os.getpid()))
        self.assertTrue(m.overview(self.ctx, {})["preparing"]["busy"])
        self.assertEqual(m.overview(self.ctx, {"only": "preparing"}), {"preparing": busy})   # the page's poll
        with self.assertRaises(ApiError):
            m.overview(self.ctx, {"only": "nosuch"})
        plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
        self.assertTrue(plan["blocked"].startswith(m.PREPARING))
        refused = self.assert_preparing(lambda: m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True}))
        self.assertEqual(refused.details["pid"], os.getpid())
        self.assertIn(str(os.getpid()), refused.message)
        m._st(self.ctx).scan = {"id": "s1", "folder": self.cache,
                                "damaged": [{"path": library[2], "rel": "x", "why": "w", "bytes": 0}]}
        self.assert_preparing(lambda: m.start_quarantine(self.ctx, {"scan": "s1", "confirm": True}))
        write(os.path.join(self.data, "cache-quarantine", "20261201", "x"), b"q")
        old = m.cleanup_plan(self.ctx, {"kind": "quarantine"})
        self.assert_preparing(lambda: m.run_cleanup(self.ctx, {"plan": old["plan"], "confirm": True}))
        for path in library + [os.path.join(self.cache, "shaders", "a.spv"),
                               os.path.join(self.data, "cache-quarantine", "20261201", "x")]:
            self.assertTrue(os.path.isfile(path), path)
        self.assertEqual([job for job in self.ctx.jobs.list() if job["name"] in ("cleanup", "cache-quarantine")], [])
        # A second preparation is not started from the tools page while the warm holds its lock.
        self.assert_preparing(lambda: m.run_action(self.ctx, {"action": "prepare"}))
        self.assertEqual(self.spawned, [])
        # The other clean-ups do not touch the cache: a preparation does not hold them up.
        self.assertIsNone(m.cleanup_plan(self.ctx, {"kind": "logs"})["blocked"])
        # When the warm has ended (its pid is gone), the same file is a leftover: the clean-up goes on.
        self.assertIsNone(m.warm_lock(self.cache, alive=lambda pid: False))

    def test_the_pid_a_lock_names(self):
        for data, pid in ((b"1234", 1234), (b"1234\nstarted 2026-12-02\n", 1234), (b"pid=1234", 1234),
                          (b"pid: 77 since 1764600000", 77), (b'{"pid": 4321, "started_unix": 1}', 4321),
                          (b"", None), (b"   ", None), (b"abc", None), (b"0", None), (b'{"pid": true}', None),
                          (b"\xff\xfe", None),
                          # Past a DWORD: OpenProcess would cut 4294967300 to pid 4, the System process, "alive".
                          (b'{"pid": 4294967300}', None), (b"4294967296", None), (b"pid=4294967297", None),
                          (b'{"pid": 4294967295}', 4294967295), (b'{"pid": -5}', None)):
            self.assertEqual(m.lock_pid(data), pid, data)
        self.assertIsNone(m.warm_lock(self.cache), "no lock file")
        self.lock(b"")
        self.assertIsNone(m.warm_lock(self.cache), "an empty lock nobody holds open is a leftover")

    @unittest.skipUnless(os.name == "nt", "whether another handle holds a file open is asked of Windows")
    def test_a_lock_held_open_is_held_whatever_it_names(self):
        # A leftover naming a dead pid, opened again by a new warm that has not written its own pid yet: held, and
        # the dead pid is never given as its holder.
        path = self.lock(b"pid=999999")
        original = m.common.process_alive
        m.common.process_alive = lambda pid: False
        try:
            with open(path, "r+b"):         # (another handle with data access: as a warm keeps its lock open)
                held = m.warm_lock(self.cache, alive=lambda pid: False)
                self.assertEqual(held, {"pid": None, "open": True})
                busy = m.cache_busy(self.ctx, {})
                self.assertTrue(busy["busy"])
                self.assertEqual((busy["source"], busy["pid"]), ("lock", None))
                self.assertIn('open in another process', busy["why"])
                self.assertNotIn("999999", busy["why"])
                plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
                refused = self.assert_preparing(lambda: m.run_cleanup(self.ctx, {"plan": plan["plan"],
                                                                                  "confirm": True}))
                self.assertIsNone(refused.details["pid"])
            self.assertIsNone(m.warm_lock(self.cache))
        finally:
            m.common.process_alive = original

    def test_a_live_pid_is_named_with_the_lock_open_or_not(self):
        self.lock(b"pid=4242")
        unknown = lambda pid: None      # noqa: E731 (a start time that cannot be asked: the pid is trusted)
        self.assertEqual(m.warm_lock(self.cache, alive=lambda pid: pid == 4242, started=unknown),
                         {"pid": 4242, "open": False})
        self.assertIsNone(m.warm_lock(self.cache, alive=lambda pid: False, started=unknown))

    def test_a_pid_given_again_after_the_lock_was_written_is_a_leftover(self):
        # A warm crashed and left its lock; Windows gave its pid to a process that started after the lock was
        # written. That process is alive, but it never wrote the lock: the clean-up is not held up by it.
        path = self.lock(b"pid=4242")
        written = os.stat(path).st_mtime
        alive = lambda pid: pid == 4242     # noqa: E731
        self.assertIsNone(m.warm_lock(self.cache, alive=alive, started=lambda pid: written + 60))
        original = m.common.process_alive, m.process_started
        m.common.process_alive, m.process_started = alive, (lambda pid: written + 60)
        try:
            self.assertFalse(m.cache_busy(self.ctx, {})["busy"])
            plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
            self.assertIsNone(plan["blocked"])
            self.assertNotIn(os.path.join("pipelines", "warm.lock"), [item["name"] for item in plan["items"]])
        finally:
            m.common.process_alive, m.process_started = original
        # Started before the write, or within a file time's grain of it: the writer, so the lock is held.
        for began in (written - 3600, written, written + m.LOCK_START_SLACK - 0.5):
            self.assertEqual(m.warm_lock(self.cache, alive=alive, started=lambda pid, began=began: began),
                             {"pid": 4242, "open": False}, began)
        # A start time that cannot be told (a process not ours to open, a broken hook) is trusted.
        self.assertEqual(m.warm_lock(self.cache, alive=alive, started=lambda pid: None)["pid"], 4242)
        self.assertEqual(m.warm_lock(self.cache, alive=alive, started=lambda pid: 1 / 0)["pid"], 4242)

    @unittest.skipUnless(os.name == "nt", "a process's start time is asked of Windows")
    def test_the_start_of_a_process_is_read(self):
        began = m.process_started(os.getpid())
        self.assertIsNotNone(began)
        self.assertLessEqual(began, time.time() + 1)
        self.assertGreater(began, time.time() - 7 * 24 * 3600)
        path = self.lock(str(os.getpid()).encode("ascii"))
        self.assertLessEqual(began, os.stat(path).st_mtime + m.LOCK_START_SLACK)
        for pid in (0, -1, 2 ** 32, True, "12"):
            self.assertIsNone(m.process_started(pid), pid)

    def test_the_runners_preparation_refuses(self):
        write(os.path.join(self.cache, "shaders", "a.spv"), b"s")
        plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
        self.ctx.modules["runner"] = types.SimpleNamespace(busy_kind=lambda: "prepare", is_running=lambda: True,
                                                           routes=lambda ctx: {})
        self.assert_preparing(lambda: m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True}), exact=True)
        # A play start at its shader stages prepares as well; in the game itself the refusal names the game.
        for stage, preparing in (("shaders", True), ("pipelines", True), ("run", False)):
            self.ctx.modules["runner"] = types.SimpleNamespace(
                busy_kind=lambda: "play", is_running=lambda: True, routes=lambda ctx: {},
                state=lambda ctx, stage=stage: {"run": {"stage": stage, "busy": True}})
            if preparing:
                self.assert_preparing(lambda: m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True}))
            else:
                with self.assertRaises(ApiError) as caught:
                    m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})
                self.assertEqual(caught.exception.status, 409)
                self.assertIn("The game is running", caught.exception.message)
        self.assertTrue(os.path.isfile(os.path.join(self.cache, "shaders", "a.spv")))

    def test_a_shader_center_job_refuses_until_it_ends(self):
        write(os.path.join(self.cache, "shaders", "a.spv"), b"s")
        gate = threading.Event()
        job = self.ctx.jobs.start("shaders-check", lambda progress: gate.wait(10) and None,
                                  title='Shader cache check')
        try:
            busy = m.cache_busy(self.ctx, {})
            self.assertEqual(busy["source"], "job")
            self.assertIn('Shader cache check', busy["why"])
            plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
            self.assert_preparing(lambda: m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True}))
        finally:
            gate.set()
            self.ctx.jobs.wait(job, 10)
        self.assertFalse(m.cache_busy(self.ctx, {})["busy"])
        answer = m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})
        self.assertEqual(self.ctx.jobs.wait(answer["job"], 10)["state"], "done")

    def test_a_preparation_that_begins_stops_the_clean_up_between_items(self):
        write(os.path.join(self.cache, "images", "i.dds"), b"i" * 5)
        write(os.path.join(self.cache, "shaders", "a.spv"), b"s" * 5)
        plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
        self.assertEqual([item["name"] for item in plan["items"]], ["images" + os.sep, "shaders" + os.sep])
        original = m._set_aside

        def then_a_warm(path, to):
            got = original(path, to)
            self.lock(str(os.getpid()).encode("ascii"))       # a warm starts after the first item
            return got

        m._set_aside = then_a_warm
        try:
            answer = m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})
            job = self.ctx.jobs.wait(answer["job"], 10)
        finally:
            m._set_aside = original
        self.assertEqual(job["state"], "failed", job)
        self.assertTrue(job["error"].startswith(m.PREPARING), job["error"])
        self.assertIn("1 of 2", job["error"])
        self.assertFalse(os.path.exists(os.path.join(self.cache, "images")))
        self.assertTrue(os.path.isfile(os.path.join(self.cache, "shaders", "a.spv")))


class KeptFilesTests(ShaderCenterBase):
    def test_the_plan_never_lists_the_book_the_lists_or_the_ledgers(self):
        for name in self.KEPT:
            self.assertIn(name, m.PIPELINE_LISTS_KEPT)
        kept = [write(os.path.join(self.pipelines, name), b"k" * 3) for name in self.KEPT]
        kept.append(write(os.path.join(self.pipelines, "early-pipelines.txt.bak"), b"previous"))
        kept.append(write(os.path.join(self.pipelines, "runs", "1202-074833-made.tsv"), b"key\thow\tms\n"))
        kept.append(self.lock(b""))       # nobody holds it: a leftover, still never moved
        if os.name == "nt":               # (a case-insensitive file system: the same names in other letters)
            os.replace(kept[0], os.path.join(self.pipelines, "Known-Pipelines.BIN"))
            kept[0] = os.path.join(self.pipelines, "Known-Pipelines.BIN")
        gone = self.library() + [
            write(os.path.join(self.pipelines, "warm-done.txt"), b"fp key\n"),      # what the warm made: not kept
            write(os.path.join(self.pipelines, "warm-parts", "0.bin"), b"p" * 9),
            write(os.path.join(self.pipelines, "names", "q.bin"), b"q"),
            write(os.path.join(self.cache, "status", "plan.json"), b"{}"),
            write(os.path.join(self.cache, "shaders", "a.spv"), b"s")]
        plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
        listed = " ".join(item["name"].lower() for item in plan["items"])
        for path in kept:
            self.assertNotIn(os.path.basename(path).lower(), listed)
        self.assertNotIn("runs", [item["name"].rstrip("\\/").split(os.sep)[-1] for item in plan["items"]])
        self.assertEqual(sorted(name.rstrip("\\/") for name in plan["keeps"]),
                         sorted(os.path.relpath(path, self.cache) if "runs" not in path else os.path.join("pipelines", "runs")
                                for path in kept))
        self.assertTrue(plan["aside"])
        answer = m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})
        job = self.ctx.jobs.wait(answer["job"], 10)
        self.assertEqual(job["state"], "done", job)
        for path in kept:
            self.assertTrue(os.path.isfile(path), path)
        for path in gone:
            self.assertFalse(os.path.exists(path), path)
            self.assertTrue(os.path.isfile(os.path.join(self.aside(), os.path.relpath(path, self.cache))), path)

    def test_an_empty_lock_is_never_called_broken(self):
        old = time.time() - 7200
        write(os.path.join(self.pipelines, "warm.lock"), b"", old)
        write(os.path.join(self.pipelines, "x.bin"), b"", old)
        scan = m.cache_scan(self.cache)
        self.assertEqual([item["rel"] for item in scan["damaged"]], [os.path.join("pipelines", "x.bin")])


class LibraryTogetherTests(ShaderCenterBase):
    def test_which_files_belong_to_a_library(self):
        for name, stem in (("host-pipelines.bin", "host-pipelines"), ("HOST-PIPELINES.META.JSON", "host-pipelines"),
                           ("host-pipelines.names", "host-pipelines"), ("host-pipelines.bin.bak", "host-pipelines"),
                           ("host-pipelines.names.bak", "host-pipelines"), ("host-pipelines.bak", "host-pipelines"),
                           ("host-pipelines.610.88.bin", "host-pipelines.610.88"),
                           ("host-pipelines.610.88.meta.json", "host-pipelines.610.88"),
                           ("host-pipelines.next", "host-pipelines"), ("HOST-PIPELINES.NEXT", "host-pipelines"),
                           ("host-pipelines.next.bak", "host-pipelines"),
                           ("host-pipelines.610.88.next", "host-pipelines.610.88"),
                           ("host-pipelines.tmp", ""), ("host-pipelines.tmp-4242-0", ""),
                           ("host-pipelines.tmp-4242", ""), ("host-pipelines.bin.tmp", ""), ("known-pipelines.bin", ""),
                           ("early-pipelines.txt.bak", ""), ("host-pipelinesx.bin", ""), ("names", "")):
            self.assertEqual(m.library_stem(name), stem, name)

    def test_a_clean_up_moves_the_library_with_its_sidecars(self):
        # host-pipelines.next: the generation a save left beside the mapped .bin, renamed over it at the next start.
        library = self.library() + [write(os.path.join(self.pipelines, "host-pipelines.names.bak"), b"o" * 8),
                                    write(os.path.join(self.pipelines, "host-pipelines.next"), b"N" * 48)]
        write(os.path.join(self.pipelines, "host-pipelines.tmp"), b"t" * 4)     # a write in progress: its own item
        previous = self.library("host-pipelines.610.88")
        write(os.path.join(self.pipelines, "p.bin"), b"p")
        plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
        groups = {item["name"]: item for item in plan["items"] if item.get("members")}
        self.assertEqual(sorted(groups), [os.path.join("pipelines", "host-pipelines.610.88.bin"),
                                          os.path.join("pipelines", "host-pipelines.bin")])
        self.assertEqual(sorted(groups[os.path.join("pipelines", "host-pipelines.bin")]["members"]),
                         sorted(os.path.basename(path) for path in library))
        self.assertNotIn(os.path.join("pipelines", "host-pipelines.next"),
                         [item["name"] for item in plan["items"]])
        self.assertIn(os.path.join("pipelines", "host-pipelines.tmp"), [item["name"] for item in plan["items"]])
        self.assertEqual(plan["count"], 4)
        self.assertEqual(plan["files"], len(library) + len(previous) + 2)
        self.assertEqual(plan["bytes"], sum(os.path.getsize(path) for path in library + previous) + 1 + 4)
        answer = m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})
        job = self.ctx.jobs.wait(answer["job"], 10)
        self.assertEqual(job["state"], "done", job)
        self.assertEqual(job["result"]["failed"], 0)
        for path in library + previous:
            self.assertFalse(os.path.exists(path), path)
            self.assertTrue(os.path.isfile(os.path.join(self.aside(), "pipelines", os.path.basename(path))), path)

    def test_a_library_that_cannot_move_whole_stays_whole(self):
        library = self.library()
        write(os.path.join(self.cache, "shaders", "a.spv"), b"s")
        original = m._move

        def refuse_the_names(source, target):
            if source.endswith(".names"):
                raise PermissionError(13, "held by another program", source)
            return original(source, target)

        m._move = refuse_the_names
        try:
            plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
            answer = m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})
            job = self.ctx.jobs.wait(answer["job"], 10)
        finally:
            m._move = original
        self.assertEqual(job["state"], "done", job)
        self.assertEqual(job["result"]["failed"], 3)
        for path in library:            # the library never stays without its meta, nor the meta without it
            self.assertTrue(os.path.isfile(path), path)
        self.assertFalse(os.path.exists(os.path.join(self.aside(), "pipelines")))
        self.assertTrue(os.path.isfile(os.path.join(self.aside(), "shaders", "a.spv")))
        self.assertEqual(job["result"]["stranded"], 0)
        self.assertNotIn("разделилась", job["result"]["text"])

    def test_a_library_that_cannot_be_put_back_is_named_split(self):
        library = self.library()
        original = m._move

        def refuse_the_names_and_the_way_back(source, target):
            # .bin and .meta.json go first (sorted), .names is refused, and of the two moved back the .bin is too.
            if source.endswith(".names") or (source.endswith(".bin") and "cache-quarantine" in source):
                raise PermissionError(13, "held by another program", source)
            return original(source, target)

        m._move = refuse_the_names_and_the_way_back
        try:
            plan = m.cleanup_plan(self.ctx, {"kind": "shader-cache"})
            answer = m.run_cleanup(self.ctx, {"plan": plan["plan"], "confirm": True})
            job = self.ctx.jobs.wait(answer["job"], 10)
        finally:
            m._move = original
        self.assertEqual(job["state"], "done", job)
        result = job["result"]
        stranded = os.path.join(self.aside(), "pipelines", "host-pipelines.bin")
        self.assertTrue(os.path.isfile(stranded))
        self.assertFalse(os.path.exists(library[0]))
        for path in library[1:]:        # the meta went back, the name index never left
            self.assertTrue(os.path.isfile(path), path)
        self.assertEqual((result["failed"], result["stranded"]), (2, 1))
        self.assertEqual(result["freed"], os.path.getsize(stranded))
        self.assertIn("could not move: 2 files", result["text"])
        self.assertIn(os.path.dirname(stranded), result["text"])
        self.assertIn(self.pipelines, result["text"])
        self.assertIn("could not move: 2 files", result["text"])

    def test_move_together_reports_what_it_could_not_put_back(self):
        pairs = [(path, os.path.join(self.tmp, "q", os.path.basename(path))) for path in self.library()]
        size = sum(os.path.getsize(source) for source, _target in pairs)
        self.assertEqual(m.move_together(pairs), (size, 0, []))
        self.assertTrue(all(os.path.isfile(target) for _source, target in pairs))
        back = [(target, source) for source, target in pairs]
        original = m._move

        def refuse_the_last(source, target):
            if source.endswith(".names"):
                raise PermissionError(13, "held", source)
            return original(source, target)

        m._move = refuse_the_last
        try:
            self.assertEqual(m.move_together(back), (0, 3, []))        # all put back where they were
        finally:
            m._move = original
        self.assertTrue(all(os.path.isfile(target) for _source, target in pairs))
        self.assertEqual(m.split_text([]), "")

    def test_a_broken_sidecar_takes_its_library_to_the_quarantine(self):
        now = time.time()
        old = now - 7200
        library = self.library(mtime=old)
        write(library[2], b"", old)                         # the name index: empty, an hour old, "broken"
        library.append(write(os.path.join(self.pipelines, "host-pipelines.next"), b"N" * 48, old))   # its next one
        previous = self.library("host-pipelines.610.88", mtime=old)
        leftover = write(os.path.join(self.pipelines, "lib.tmp"), b"part", old)
        ctx = self.make_ctx(can_run=True)
        answer = m.start_cache_scan(ctx, {})
        public = ctx.jobs.wait(answer["job"], 10)["result"]
        self.assertEqual(public["damaged_count"], 2)
        self.assertEqual(public["damaged_library"], 1)
        answer = m.start_quarantine(ctx, {"scan": public["id"], "confirm": True})
        done = ctx.jobs.wait(answer["job"], 10)
        self.assertEqual(done["state"], "done", done)
        result = done["result"]
        self.assertEqual((result["moved"], result["along"], result["failed"]), (5, 3, 0))
        for path in library + [leftover]:
            self.assertFalse(os.path.exists(path), path)
            self.assertTrue(os.path.isfile(os.path.join(result["target"], "pipelines", os.path.basename(path))), path)
        for path in previous:           # another library, whole and not broken: it stays
            self.assertTrue(os.path.isfile(path), path)


class PackageTests(Base):
    """A Cognac package as the active runtime: its own folders, logs, cache, libraries and sizes, its build card, and the
    other project's commands refused."""

    VERSION = "1.5.0.0"

    def setUp(self):
        super().setUp()
        self.root = os.path.join(self.tmp, "Cognac package")
        now = time.time()
        for name, data in (("bin/Cognac.exe", b"E" * 100), ("bin/launch.ps1", b"#" * 10),
                           ("bin/dlss/nvngx_dlss.dll", b"N" * 50), ("bin/fsr/amd_fidelityfx_loader_dx12.dll", b"A" * 5),
                           ("data/7952987A/saves/0009/c/Player~1/v1/manifest", b"M" * 7), ("data/stalls.log", b"s" * 3),
                           ("data/save-backups/20261215.zip", b"Z" * 11), ("mods/Trainer.asi", b"T" * 13),
                           ("mods/readme.txt", b"r"), ("backup/runtime-1.4.0.0-x/bin/Cognac.exe", b"O" * 17)):
            write(os.path.join(self.root, *name.split("/")), data)
        write(self.place("cache", "shaders", "a.dxil"), b"c" * 20, now - 99999)
        write(self.place("cache", "pipelines", "left.tmp"), b"", now - 99999)      # (no verdict on Cognac's cache)
        write(self.place("cache", "dstorage", "d"), b"d" * 4, now - 99999)
        write(self.place("logs", "play.log"), b"2026-12-15T00:00:01Z ERROR larp: something\n", now)
        write(self.place("logs", "prewarm.log"), b"warm\n", now - 50)
        write(self.place("logs", "frames.csv"), b"x")
        for name, code, age in (("2026-12-14_10-00-00_city", "0", 200), ("2026-12-15_10-00-00_city-2", "-1073741819", 100)):
            write(self.place("logs", "runs", name, "play.log"), name.encode("ascii") + b"\n", now - age)
            write(self.place("logs", "runs", name, "run.txt"), f"label    city\nexit     {code}\n".encode("ascii"))
        write(self.place("logs", "runs", "2026-12-13_10-00-00_cut", "play.log"), b"cut off\n", now - 300)
        self.record = {"id": "p1", "adapter": "cognac-package", "path": self.root, "version": "v" + self.VERSION,
                       "exe": self.place("bin", "Cognac.exe"), "build": "City", "status": "supported"}
        self.runtimes = types.SimpleNamespace(
            active=lambda ctx: self.record, notices=lambda ctx: {"alerts": [{"id": "x", "text": "Upscaler not found."}]},
            _ve_read=lambda root: {"profile": "metro", "output": "2560x1440"},
            launch_plan=lambda ctx: {"argv": ["powershell", "-File", self.place("bin", "launch.ps1"), "-CognacMode", "clear"]})
        self.ctx.modules["runtimes"] = self.runtimes

    def place(self, *parts: str) -> str:
        return os.path.join(self.root, *parts)

    def sources(self) -> str:
        folder = os.path.join(self.repo, "runtime-src")
        write(os.path.join(folder, "Cargo.toml"), b"[workspace]\n")
        return write(os.path.join(folder, "build-city.ps1"), b"$env:COGNAC_BUILD = 'v1.6.0.0-city'\nexit 0\n")

    def test_the_folders_are_the_packages(self):
        known = m.folders(self.ctx)
        self.assertEqual(known["runtime"]["path"], self.root)
        self.assertEqual(known["saves"]["path"], self.place("data", "7952987A", "saves"))
        self.assertEqual(known["save_backups"]["path"], self.place("data", "save-backups"))
        self.assertEqual(known["cache"]["path"], self.place("cache"))
        self.assertEqual(known["logs"]["path"], self.place("logs"))
        self.assertNotIn("Leonida", "".join(entry["path"] for entry in known.values()))
        self.assertEqual(m.open_thing(self.ctx, {"what": "logs"})["would_open"], self.place("logs"))
        # What another runtime left on the PC is named only where it is.
        self.assertFalse({"other_data", "other_logs", "captures"} & set(known))
        os.makedirs(self.core.logs_dir())
        self.assertEqual(m.folders(self.ctx)["other_logs"]["path"], self.core.logs_dir())

    def test_the_logs_are_the_packages(self):
        self.ctx.write_json("runs", [{"when": 1, "verdict": "ok", "tone": "ok", "log_path": self.place("logs", "play.log")}])
        listed = m.logs_list(self.ctx, {})
        self.assertTrue(listed["package"])
        self.assertEqual(listed["folder"], self.place("logs"))
        self.assertEqual([row["id"] for row in listed["logs"]],
                         ["play.log", "prewarm.log", "runs/2026-12-15_10-00-00_city-2", "runs/2026-12-14_10-00-00_city",
                          "runs/2026-12-13_10-00-00_cut"])
        by_id = {row["id"]: row for row in listed["logs"]}
        self.assertEqual(by_id["play.log"]["run"]["verdict"], "ok")
        self.assertEqual(by_id["runs/2026-12-14_10-00-00_city"]["run"]["tone"], "ok")
        self.assertEqual(by_id["runs/2026-12-15_10-00-00_city-2"]["run"]["tone"], "bad")
        self.assertIsNone(by_id["runs/2026-12-13_10-00-00_cut"]["run"], "no run.txt: how it ended is not known")
        self.assertTrue(by_id["runs/2026-12-14_10-00-00_city"]["kept"])
        tail = m.logs_tail(self.ctx, {"id": "runs/2026-12-14_10-00-00_city"})
        self.assertEqual(tail["lines"], ["2026-12-14_10-00-00_city"])
        self.assertIn("ERROR", m.logs_tail(self.ctx, {"id": "play.log"})["error_line"])
        for wrong in ("frames.csv", "runs/../play.log", "runs/nothing", "..\\cognac-settings.json"):
            with self.subTest(id=wrong), self.assertRaises(ApiError) as caught:
                m.logs_tail(self.ctx, {"id": wrong})
            self.assertEqual(caught.exception.status, 404)

    def test_its_cache_is_counted_and_never_judged_or_cleaned(self):
        answer = m.start_cache_scan(self.ctx, {})
        done = self.ctx.jobs.wait(answer["job"], 10)
        self.assertEqual(done["state"], "done", done)
        self.assertEqual((done["result"]["bytes"], done["result"]["damaged_count"]), (24, 0))
        self.assertFalse(done["result"]["judged"])
        shown = m.overview(self.ctx, {})
        self.assertEqual(shown["cache_folder"], self.place("cache"))
        self.assertEqual(shown["cache"]["bytes"], 24)
        self.assertEqual(shown["logs_folder"], self.place("logs"))
        # The clean-ups work in the other project's folders only, and are offered only where those are.
        self.assertEqual(m.storage_info(self.ctx, {})["cleanups"], [])
        for kind in m.CLEANUPS:
            plan = m.cleanup_plan(self.ctx, {"kind": kind})
            self.assertEqual(plan["count"], 0, kind)
            self.assertFalse(plan["folder"].startswith(self.root), kind)
        for i in range(7):
            write(os.path.join(self.core.logs_dir(), f"play-1201-0000{i}.log"), b"x", time.time() - i)
        self.assertEqual(m.storage_info(self.ctx, {})["cleanups"], ["logs"])
        # Another runtime chosen: the count of this cache is not shown for that one's.
        self.ctx.modules["runtimes"] = types.SimpleNamespace(active=lambda ctx: None)
        self.assertIsNone(m.overview(self.ctx, {})["cache"])

    def test_the_sizes_are_split_by_the_packages_parts(self):
        self.game({"game_scarlett_master.exe": b"G" * 1000})
        write(os.path.join(self.core.logs_dir(), "play-1201-000000.log"), b"l" * 9)
        counted = m.storage_scan(self.ctx, False, FakeProgress())
        kinds = {kind["id"]: kind["bytes"] for kind in counted["kinds"]}
        files = 0
        for base, _dirs, names in os.walk(self.root):
            files += sum(os.path.getsize(os.path.join(base, name)) for name in names)
        self.assertEqual(kinds["game"], 1000)
        self.assertEqual({key: kinds[key] for key in ("cache", "saves", "save_backups", "data_other", "mods", "former", "other")},
                         {"cache": 24, "saves": 7, "save_backups": 11, "data_other": 3, "mods": 14, "former": 17, "other": 9})
        own = ("runtime", "cache", "saves", "save_backups", "data_other", "logs", "mods", "former")
        self.assertEqual(sum(kinds[key] for key in own), files, "each file of the package is counted once")
        self.assertEqual(counted["folders"]["runtime"]["bytes"], files)
        self.assertEqual(counted["folders"]["data"]["bytes"], 21)
        m._save(self.ctx, "storage", counted)
        info = m.storage_info(self.ctx, {})
        self.assertTrue(info["package"])
        self.assertEqual({row["id"]: row.get("bytes") for row in info["folders"]}["saves"], 7)
        # Read back from maintenance.json, a kind's name is said in the interface's language again.
        self.assertTrue(all(isinstance(kind["label"], common.Msg) for kind in info["scan"]["kinds"]), info["scan"]["kinds"])
        self.ctx.modules["runtimes"] = types.SimpleNamespace(active=lambda ctx: None)
        self.assertIsNone(m.storage_info(self.ctx, {})["scan"], "counted for the package: not another runtime's sizes")

    def test_a_ready_made_package_says_so(self):
        card = m.overview(self.ctx, {})["cognac"]
        self.assertEqual((card["package"]["name"], card["package"]["version"], card["package"]["bytes"]),
                         ("Cognac", self.VERSION, 100))
        self.assertFalse(card["sources"]["present"])
        with self.assertRaises(ApiError) as caught:
            m.run_action(self.ctx, {"action": "build-cognac", "confirm": True})
        self.assertEqual(caught.exception.status, 409)
        self.assertIn("ready-made package", caught.exception.message)
        self.assertEqual(self.spawned, [])

    def test_the_sources_are_built_by_their_own_script(self):
        script = self.sources()
        card = m.overview(self.ctx, {})["cognac"]
        self.assertEqual((card["sources"]["present"], card["sources"]["version"], card["sources"]["built"]), (True, "1.6.0.0", None))
        with self.assertRaises(ApiError) as caught:
            m.run_action(self.ctx, {"action": "build-cognac"})
        self.assertEqual(caught.exception.status, 400, "not confirmed")
        if common.WINDOWS:
            answer = m.run_action(self.ctx, {"action": "build-cognac", "confirm": True})
            self.assertTrue(answer["preview"])
            self.assertEqual(answer["would_run"], ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script])
        write(os.path.join(self.repo, "runtime-src", "target", "release", "Cognac.exe"), b"B" * 30)
        self.assertEqual(m.overview(self.ctx, {})["cognac"]["sources"]["bytes"], 30)
        self.assertEqual(self.spawned, [])
        # Another project's checkout shows its own builds instead.
        write(m.build_script(self.ctx), b"# the build script of a Leonida checkout\n")
        self.assertIsNotNone(m.overview(self.ctx, {})["cognac"], "the package stays the active runtime")
        self.ctx.modules["runtimes"] = types.SimpleNamespace(active=lambda ctx: None)
        self.assertIsNone(m.overview(self.ctx, {})["cognac"])

    @unittest.skipUnless(common.WINDOWS, "a Windows script")
    def test_a_build_tells_its_lines_and_its_end(self):
        script = self.sources()
        ctx = self.make_ctx(can_run=True)
        ctx.modules["runtimes"] = self.runtimes
        ran = []
        real = common.run_process
        common.run_process = lambda ctx, command, cwd=None, on_line=None, progress=None, **_more: (
            ran.append(command), on_line("   Compiling larp v1.6.0"), 0)[-1]
        try:
            done = ctx.jobs.wait(m.run_action(ctx, {"action": "build-cognac", "confirm": True})["job"], 10)
        finally:
            common.run_process = real
        self.assertEqual(done["state"], "done", done)
        self.assertEqual(ran, [["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script]])
        self.assertIn("installed runtime was not changed", done["result"]["text"])
        self.assertIn("   Compiling larp v1.6.0", ctx.log_tail(50)["lines"])

    def test_what_only_the_other_runtime_has_is_refused_with_the_place_to_go(self):
        for action, words in (("dry-run", "Settings selection"), ("get-dlss", "Components")):
            with self.subTest(action=action), self.assertRaises(ApiError) as caught:
                m.run_action(self.ctx, {"action": action, "confirm": True})
            self.assertEqual(caught.exception.status, 409)
            self.assertIn(words, caught.exception.message)
        self.ctx.modules["config"] = types.SimpleNamespace(set_option=lambda *a, **k: self.fail("the other runtime's option"))
        with self.assertRaises(ApiError) as caught:
            m.reset_title_graphics(self.ctx, {"confirm": True})
        self.assertIn("Graphics", caught.exception.message)

    def test_the_libraries_are_the_packages(self):
        found = m.dlss_files(self.ctx)
        self.assertEqual((found["present"], found["bytes"], found["amd_present"], found["package"]), (True, 50, True, True))
        os.remove(self.place("bin", "dlss", "nvngx_dlss.dll"))
        self.assertFalse(m.dlss_files(self.ctx)["present"])

    def test_the_report_tells_the_packages_settings(self):
        text = m.diagnostics_report(self.ctx, home="C:\\Users\\Nobody", facts={})
        self.assertIn("Cognac.exe: built", text)
        self.assertIn("profile=metro, output=2560x1440", text)
        self.assertIn('<runtime folder>\\bin\\launch.ps1" -CognacMode clear', text)
        self.assertNotIn(self.root, text)
        self.assertIn("! Upscaler not found.", text)
        self.assertNotIn("leonida.exe", text)
        self.assertNotIn("Get-NVIDIA-DLSS", text)


class RouteTests(Base):
    def test_routes_are_named_as_the_server_wants(self):
        import re
        for method, path in m.routes(self.ctx):
            self.assertIn(method, ("GET", "POST"))
            self.assertRegex(path, r"^/(?:api|media)/maintenance/[a-z0-9][a-z0-9_/-]*$")
        self.assertFalse([p for _m, p in m.routes(self.ctx) if re.search(r"path|file", p)])

    def test_overview_and_state_answer_json(self):
        self.manifest(FILES)
        common.to_json(m.overview(self.ctx, {}))
        common.to_json(m.state(self.ctx))

    def test_numbers_in_the_interface_language(self):
        self.assertEqual(m.size_text(20.5 * 1024 ** 3), "20.5\u00a0GB")
        self.assertEqual(m.size_text(512), "512\u00a0B")
        self.assertEqual(m.number(1234.5, 1), "1,234.5")
        self.assertEqual(m.duration_text(185), "3\u00a0min 05\u00a0s")
        self.assertEqual(m.plural(22, *common.pl("file|files")), "files")
        self.assertEqual(m.plural(1, *common.pl("file|files")), "file")
        common.set_language("ru")
        try:
            self.assertEqual(m.number(1234.5, 1), "1\u00a0234,5")
            self.assertEqual(m.plural(22, *common.pl("file|files")), "файла")
            self.assertEqual(m.duration_text(185), "3\u00a0мин 05\u00a0с")
        finally:
            common.set_language("en")


if __name__ == "__main__":
    unittest.main()
