#!/usr/bin/env python3
"""The launcher's "Compare A/B" (launcher/cognac/backend/compare.py), the last session's hitches, and the name a start
can give its session (backend/runner.py).

    python -I tests/test_cognac_compare_page.py

THE GAME IS NEVER STARTED, and no runtime program is. The runtimes are made-up packages in a temp folder
(launcher/cognac/tools/fixtures.py: a few hundred bytes in place of Cognac.exe), the sessions are small made-up
frames.csv files, and a "start" is a stand-in object that ends when told to. One test (WholeStart) lets the runner run
the package's copy of the shipped launch script for real, with Python's own venv launcher in place of Cognac.exe.

Covered: both sides get the same settings and their own label; what one of the two runtimes does not take is off on
both; a runtime that keeps no frame times, or a profile one side does not have, is refused in words; the preview shows
the very command a start runs and writes nothing; during a start the settings file holds the comparison's settings and
afterwards its earlier bytes, also when the start was refused, when the player changed the file meanwhile and after a
power cut; one session a side gives no verdict, three a side do; sessions with other picture settings are not
compared; a crashed, a broken, a cut-off and a left-out session are named and not counted; and the one rule for
calling a frame a hitch.
"""
from __future__ import annotations

import base64
import contextlib
import csv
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

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
COGNAC = os.path.join(REPO, "launcher", "cognac")
BACKEND = os.path.join(COGNAC, "backend")


def load(name: str, path: str):
    module = sys.modules.get(name)
    if module is not None and os.path.normcase(getattr(module, "__file__", "") or "") == os.path.normcase(path):
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = load("cognac_common", os.path.join(BACKEND, "common.py"))
runtimes = load("cognac_runtimes", os.path.join(BACKEND, "runtimes.py"))
runner = load("cognac_runner", os.path.join(BACKEND, "runner.py"))
maintenance = load("cognac_maintenance", os.path.join(BACKEND, "maintenance.py"))
fixtures = load("cognac_fixtures", os.path.join(COGNAC, "tools", "fixtures.py"))
compare = maintenance.compare
features = runtimes.features
ApiError = common.ApiError
core = common.load_core()
common.set_language("en")
ab = compare.tool()
HEADER = list(ab.analyzer().SCHEMA)

METRO = {"profile": "metro", "console": "series-s", "output": "2560x1440", "scale": "0.667", "mode": "borderless",
         "hdr": "0", "vsync": "0", "tearing": "1", "cap": "120", "pacing": "0", "upscaler": "dlss", "preset": "K",
         "sharp": "0.4", "fg": "off", "af": "16x", "controls": "mnk", "prompts": "auto", "triggers": "1", "mods": "1",
         "intro": "0", "mips": "2560", "warm": "1"}
EVERY = sorted(features.FEATURES)
# A start script of before the `cognac-features` table: only the lines of it that the launcher reads.
OLD_SCRIPT = r"""param([switch]$SeriesS, [string[]]$Set = @(), [string]$Label = '', [string]$CognacMode, [string]$GameDirectory, [switch]$WarmCache, [switch]$Launcher)
        $allowed = @{
            profile='metro|clear|quality|balanced|performance|stable25|city|classic'; console='series-s|series-x'; output='1600x900|1920x1080|2560x1440|3840x2160'
            fg='off|2x'; af='8x|16x'
        }
        if ($cfg.profile -eq 'metro') { $profileSwitches += 'COGNAC_CITY_DETAIL=1' }
        $framesFile = Join-Path $logs 'frames.csv'
"""
SWITCHES = ("COGNAC_RESOLUTION=2560x1440 COGNAC_UPSCALER=dlss COGNAC_UPSCALER_SCALE=0.667 COGNAC_DLSS_PRESET=K "
            "COGNAC_SHARPENING=0.4 COGNAC_ANISOTROPY=16x COGNAC_FRAME_GENERATION=off COGNAC_FRAME_RATE=120")


def write_session(folder: str, interval_ms: float = 50.0, seconds: float = 180, switches: str = SWITCHES, exit_code: int = 0,
                  hitches: int = 0, draws: int = 7000, options: str | None = "lighting_quality = medium\n",
                  exe: str = "A" * 64, extra_columns: tuple = ()) -> str:
    """One saved session as bin\\launch.ps1 leaves it, with made-up frames of one length (and `hitches` of 300 ms)."""
    os.makedirs(folder)
    count = int(seconds * 1000 / interval_ms)
    long = {count * (n + 1) // (hitches + 1) for n in range(hitches)}
    with open(os.path.join(folder, "frames.csv"), "w", newline="", encoding="utf-8") as f:
        out = csv.DictWriter(f, HEADER + list(extra_columns), restval="0")
        out.writeheader()
        out.writerow({"frame": 1, "t_us": 0, "interval_us": "", "draws": 0})
        clock = 0
        for i in range(count):
            us = 300_000 if i in long else int(interval_ms * 1000)
            clock += us
            out.writerow({"frame": i + 2, "t_us": clock, "interval_us": us, "draws": draws})
    if options is not None:
        with open(os.path.join(folder, "options.ini"), "w", encoding="utf-8") as f:
            f.write(options)
    with open(os.path.join(folder, "run.txt"), "w", encoding="utf-8") as f:
        f.write(f"label    {os.path.basename(folder)[20:]}\nexe      {exe}\nstarted  x\nended    y\nexit     {exit_code}\nset      {switches}\n")
    return folder


class FakeProcess:
    """In place of the start script: it runs until end() is called, which first saves a session as the script does."""

    def __init__(self):
        self.pid = 999001
        self.code = None
        self._gate = threading.Event()
        self.stdout = types.SimpleNamespace(readline=self._readline)

    def _readline(self):
        self._gate.wait(20)
        return b""

    def poll(self):
        return self.code if self._gate.is_set() else None

    def wait(self, timeout=None):
        self._gate.wait(20)
        return self.code

    def end(self, code: int = 0) -> None:
        self.code = code
        self._gate.set()


class Case(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac compare Тест ")
        self.ctx = common.Context(repo=os.path.join(self.tmp, "launcher"), settings_dir=os.path.join(self.tmp, "settings"), core=core)
        self.ctx.isolated = False               # the folders are all made up: the write path itself is what is tested
        self.ctx._other_run = lambda: False     # and never a look at what runs on this PC
        self.ctx.modules.update(runtimes=runtimes, runner=runner, maintenance=maintenance, config=types.SimpleNamespace(
            describe=lambda ctx: {"console": "series-s"}, options=lambda ctx: {}, play_command=lambda ctx, prepare_only=False: []))
        self.game = fixtures.fake_game(os.path.join(self.tmp, "Игра", "Xbox copy"))
        self.ctx.update_settings(game_dir=self.game)
        self.spawned: list = []
        hooks = runner.Hooks(core)
        hooks.spawn = self._spawn
        hooks.open_process = lambda pid: None
        self._sup, runner.SUP = runner.SUP, runner.Supervisor(hooks)
        runner.SUP.attach(self.ctx)
        self.listener = self.ctx.bus.subscribe()

    def tearDown(self):
        for item in self.spawned:
            item["process"].end()
        self.wait_idle()
        runner.SUP = self._sup
        for _ in range(40):
            shutil.rmtree(self.tmp, ignore_errors=True)
            if not os.path.exists(self.tmp):
                break
            time.sleep(0.05)

    # ---- made-up packages

    def package(self, name: str, old: bool = False, script: str | None = None, **more) -> dict:
        root = fixtures.fake_package(os.path.join(self.tmp, name), features=None if old else more.pop("features", EVERY),
                                     settings=more.pop("settings", METRO), **more)
        if old or script is not None:
            with open(os.path.join(root, "bin", "launch.ps1"), "w", encoding="utf-8") as f:
                f.write(script or OLD_SCRIPT)
        record = runtimes.identify(root)[0]
        self.assertEqual(record["status"], "supported", record["problems"])
        runtimes.remember(self.ctx, [record], "test", activate=not runtimes.active(self.ctx))
        return record

    def settings_file(self, record: dict) -> str:
        return os.path.join(record["path"], "cognac-settings.json")

    def file_bytes(self, record: dict) -> bytes:
        with open(self.settings_file(record), "rb") as f:
            return f.read()

    # ---- a comparison

    def prepare(self, a: dict, b: dict, **more) -> dict:
        return compare.new(self.ctx, {"kind": "runtimes", "a": a["id"], "b": b["id"], **more})

    def current(self) -> dict:
        return compare._load(self.ctx)["current"]

    def results(self) -> dict:
        return compare.state(self.ctx, {})["current"]["results"]

    def session(self, side: str, when: str, **more) -> str:
        own = self.current()["sides"][side]
        return write_session(os.path.join(own["root"], "logs", "runs", f"2026-12-15_{when}_{own['label']}"), **more)

    def _spawn(self, command, cwd, env=None):
        process = FakeProcess()
        record = runtimes.active(self.ctx)
        self.spawned.append({"command": [str(word) for word in command], "cwd": cwd, "process": process, "active": record["id"],
                             "file": json.loads(self.file_bytes(record).decode("utf-8-sig"))})
        return process

    def wait_idle(self) -> None:
        """Until the last start's end is written down and told (runner.Supervisor.ended ran to its end)."""
        run = runner.SUP.run
        for _ in range(400):
            if run is None or run.settled:
                return
            time.sleep(0.01)
        self.fail("the start did not end")

    def refused(self, call, *words: str, status: int | None = None) -> ApiError:
        with self.assertRaises(ApiError) as caught:
            call()
        text = str(common.localize(caught.exception.message))
        for word in words:
            self.assertIn(word, text)
        if status is not None:
            self.assertEqual(caught.exception.status, status)
        return caught.exception


class Hitches(unittest.TestCase):
    """The rule: a hitch is a frame longer than 100 ms AND longer than twice the median frame of its scene."""

    def test_ordinary_frames_are_not_hitches(self):
        found = compare.hitches([50.0] * 999 + [90.0, 99.9, 100.0], 50.0)
        self.assertEqual((found["limit"], found["count"], found["per_minute"]), (100.0, 0, 0.0))
        self.assertEqual(found["longest"], 100.0)

    def test_a_slow_scene_has_a_higher_limit(self):
        # At a steady 12.5 FPS (80 ms) a frame of 120 ms is an ordinary one; at 30 FPS the same frame is a hitch.
        self.assertEqual(compare.hitches([80.0] * 100 + [120.0, 160.0], 80.0)["count"], 0)
        self.assertEqual(compare.hitches([80.0] * 100 + [120.0, 160.1], 80.0)["count"], 1)
        self.assertEqual(compare.hitches([33.3] * 100 + [120.0], 33.3)["count"], 1)
        self.assertEqual(compare.hitch_limit(80.0), 160.0)
        self.assertEqual(compare.hitch_limit(20.0), 100.0)

    def test_a_minute_of_the_scene_is_the_unit(self):
        found = compare.hitches([50.0] * 2388 + [300.0, 300.0], 50.0)
        self.assertAlmostEqual(found["seconds"], 120.0)
        self.assertEqual((found["count"], found["per_minute"], found["longest"]), (2, 1.0, 300.0))
        self.assertEqual(compare.hitches([], 0.0)["per_minute"], 0.0)

    def test_the_median_is_the_scenes_own_p50(self):
        with tempfile.TemporaryDirectory(prefix="cognac-hitch-") as tmp:
            folder = write_session(os.path.join(tmp, "2026-12-15_10-00-00_x"), interval_ms=80.0, hitches=3)
            scenes, why = compare.frames_of(os.path.join(folder, "frames.csv"))
            self.assertIsNone(why)
            world = ab.measure(compare.pathlib.Path(folder))
            self.assertEqual(scenes["world"]["hitches"]["median"], world["p50"])
            self.assertEqual(scenes["world"]["hitches"]["limit"], 160.0)
            self.assertEqual(scenes["world"]["hitches"]["count"], 3)


class OneSession(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="cognac-session-")
        self.folder = os.path.join(self._tmp.name, "2026-12-15_10-00-00_ab-x")

    def tearDown(self):
        self._tmp.cleanup()

    def frames(self, text: str) -> str:
        write_session(self.folder)
        path = os.path.join(self.folder, "frames.csv")
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        return path

    def test_the_figures_are_the_tools_own(self):
        write_session(self.folder, hitches=4)
        found = compare.session_of(self.folder)
        world = ab.measure(compare.pathlib.Path(self.folder))
        self.assertEqual((found["state"], found["exit"]), ("ok", 0))
        for mine, theirs in (("fps", "fps"), ("low1", "low1"), ("p95", "p95"), ("p99", "p99"), ("over100", "hitch100"),
                             ("over250", "hitch250"), ("max", "max"), ("seconds", "seconds")):
            self.assertEqual(found["scenes"]["world"][mine], world[theirs], mine)
        self.assertAlmostEqual(found["scenes"]["dense"]["fps"], world["dense"])

    def test_columns_are_read_by_name(self):
        write_session(self.folder, extra_columns=("a_column_of_next_year",))
        self.assertEqual(HEADER[-2:], ["tex_send_us", "heap_pass_us"])
        self.assertEqual(compare.session_of(self.folder)["state"], "ok")

    def test_a_file_that_cannot_be_used_says_why(self):
        for text, words in (("", "the file is empty"), ("a,b,c\n1,2,3\n", "the columns of frame times are not there"),
                            ("frame,t_us,interval_us,draws\n1,0,,0\n2,5", "cut-off rows"),
                            ("frame,t_us,interval_us,draws\n2,x,y,z\n", "rows without numbers"),
                            ("frame,t_us,interval_us,draws\n1,0,,0\n2,9000,9000,20\n", "did not get past the menu")):
            with self.subTest(words):
                self.frames(text)
                found = compare.session_of(self.folder)
                self.assertEqual(found["state"], "broken")
                self.assertIn(words, str(found["why"]))
                self.assertIsNone(found["scenes"])
                shutil.rmtree(self.folder)

    def test_a_crash_a_missing_file_and_a_cut_off_save(self):
        write_session(self.folder, exit_code=-1073741819)
        found = compare.session_of(self.folder)
        self.assertEqual(found["state"], "crashed")
        self.assertIn("0xC0000005", str(found["why"]))
        self.assertIsNotNone(found["scenes"])           # what was measured until then can still be looked at
        shutil.rmtree(self.folder)
        write_session(self.folder)
        os.remove(os.path.join(self.folder, "frames.csv"))
        self.assertEqual(compare.session_of(self.folder)["state"], "broken")
        self.assertIn("no frames.csv", str(compare.session_of(self.folder)["why"]))
        shutil.rmtree(self.folder)
        write_session(self.folder)
        os.remove(os.path.join(self.folder, "run.txt"))
        self.assertEqual(compare.session_of(self.folder)["state"], "unfinished")


class Prepare(Case):
    def test_both_sides_get_the_same_settings_and_their_own_label(self):
        a, b = self.package("Cognac stable"), self.package("Cognac new", build="Cognac v1.5.0.0 - City")
        before = self.file_bytes(a), self.file_bytes(b)
        answer = self.prepare(a, b)
        sides = self.current()["sides"]
        self.assertEqual(sides["A"]["values"], sides["B"]["values"])
        self.assertEqual(sides["A"]["values"], METRO)
        labels = [sides[side]["label"] for side in "AB"]
        for side, label in zip("AB", labels):
            self.assertRegex(label, rf"^ab-\d{{6}}-\d{{6}}-{side}-[A-Za-z0-9_.-]+$")
            self.assertRegex(label, r"^[A-Za-z0-9_.-]{1,40}$")
        self.assertNotEqual(*labels)
        self.assertEqual((self.file_bytes(a), self.file_bytes(b)), before)      # nothing of a runtime is changed yet
        shown = answer["current"]
        self.assertEqual(shown["results"]["counts"], {"A": 0, "B": 0})
        self.assertEqual(shown["results"]["next"], "A")
        self.assertIn({"name": "Render scale", "value": "0.667"}, [dict(r, name=str(r["name"])) for r in shown["settings"]])
        self.assertIn("Cognac stable", shown["sides"]["A"]["name"])

    def test_the_settings_can_come_from_the_other_side(self):
        a = self.package("a")
        b = self.package("b", settings=dict(METRO, scale="0.58"))
        self.prepare(a, b, settings_from="B")
        self.assertEqual({side: own["values"]["scale"] for side, own in self.current()["sides"].items()}, {"A": "0.58", "B": "0.58"})

    def test_what_one_side_does_not_take_is_off_on_both(self):
        a = self.package("old", old=True)
        b = self.package("new", settings=dict(METRO, anisotropy_all="on", texture_pace="off", fg="4x", fg_gen="mvfg", texture_detail="1"))
        answer = self.prepare(a, b, settings_from="B")
        for side in "AB":
            values = self.current()["sides"][side]["values"]
            self.assertNotIn("anisotropy_all", values)
            self.assertNotIn("texture_pace", values)
            self.assertEqual(values["fg"], "off")               # every script wants the key itself
            self.assertEqual(values["texture_detail"], "1")     # the launcher hands it to an old script (-Set)
        notes = " ".join(note["text"] for note in answer["current"]["notes"])
        self.assertIn(features.ROWS["anisotropy_all"]["label"], notes)
        self.assertNotIn(features.ROWS["texture_pace"]["label"], notes)         # it was off anyway: nothing to say

    def test_a_profile_one_side_does_not_have_is_refused(self):
        a, b = self.package("old", old=True), self.package("new", settings=dict(METRO, profile="metro-plus"))
        self.refused(lambda: self.prepare(a, b, settings_from="B"), "old", "has no profile", status=409)
        self.assertIsNone(self.current())
        self.prepare(a, b)                                      # with the old side's own settings it goes

    def test_a_runtime_without_frame_times_is_refused_in_words(self):
        with open(os.path.join(fixtures.PACKAGE, "bin", "launch.ps1"), encoding="utf-8-sig") as f:
            script = f.read()
        a, b = self.package("a"), self.package("next", script=script.replace("frames.csv", "nothing.txt"), label="Cognac Next")
        self.refused(lambda: self.prepare(a, b), "Cognac Next", "does not save frame times", status=409)
        offered = {r["id"]: r for r in compare.state(self.ctx, {})["runtimes"]}
        self.assertTrue(offered[a["id"]]["ready"])
        self.assertFalse(offered[b["id"]]["ready"])
        self.assertIn("frame times", str(offered[b["id"]]["why"]))

    def test_the_shipped_next_script_keeps_frame_times(self):
        """Cognac Next saves frames.csv as the stable runtime does: the comparison takes it for a side."""
        path = os.path.join(REPO, "runtime-next", "package", "bin", "launch.ps1")
        if not os.path.isfile(path):
            self.skipTest("no runtime-next in this checkout")
        with open(path, encoding="utf-8-sig") as f:
            self.assertIn("frames.csv", f.read())

    def test_two_profiles_differ_in_the_profile_and_its_own_switches_only(self):
        a = self.package("one")
        compare.new(self.ctx, {"kind": "profiles", "runtime": a["id"], "a": "metro", "b": "metro-plus"})
        left, right = (self.current()["sides"][side]["values"] for side in "AB")
        self.assertEqual(left, METRO)
        self.assertEqual(right, {**METRO, "profile": "metro-plus", "sharp": "1", **features.PROFILE_EXTRAS["metro-plus"]})
        shown = compare.state(self.ctx, {})["current"]
        self.assertEqual({row["name"] for row in shown["differ"]},
                         {"Sharpness", *(features.ROWS[key]["label"] for key in features.PROFILE_EXTRAS["metro-plus"])})
        self.assertIn("a different picture", " ".join(note["text"] for note in shown["notes"]))

    def notes(self) -> str:
        return " ".join(note["text"] for note in compare.state(self.ctx, {})["current"]["notes"])

    def test_each_profile_has_the_sharpness_the_graphics_page_gives_it(self):
        # RCAS at 0.4 is much softer than NIS at 0.4: Metro+ is played, and so compared, with 1.
        a = self.package("one")
        compare.new(self.ctx, {"kind": "profiles", "runtime": a["id"], "a": "metro", "b": "metro-plus"})
        shown = compare.state(self.ctx, {})["current"]
        self.assertIn({"name": "Sharpness", "a": "0.4 (NIS)", "b": "1 (RCAS)"}, shown["differ"])
        self.assertNotIn("Sharpness", {row["name"] for row in shown["settings"]})
        self.assertIn('has 0.4 (NIS), "Metro+ 2К" has 1 (RCAS); to the eye they are about equal.', self.notes())
        self.assertNotIn("Kept the same", self.notes())
        # The other way round, and for a profile that says nothing of sharpness: 1 goes back to 0.4 with the filter.
        b = self.package("two", settings={**METRO, "profile": "metro-plus", "sharp": "1", **features.PROFILE_EXTRAS["metro-plus"]})
        for other in ("metro", "clear"):
            compare.new(self.ctx, {"kind": "profiles", "runtime": b["id"], "a": "metro-plus", "b": other})
            self.assertEqual([self.current()["sides"][side]["values"]["sharp"] for side in "AB"], ["1", "0.4"], other)
            self.assertEqual([self.current()["sides"][side]["sharpener"] for side in "AB"], ["rcas", "nis"], other)

    def test_a_metro_plus_written_by_hand_has_its_profiles_switches(self):
        # The file names the profile only: its start turns the switches on, so the page lists them and Metro has them off.
        a = self.package("one", settings=dict(METRO, profile="metro-plus", sharp="1"))
        compare.new(self.ctx, {"kind": "profiles", "runtime": a["id"], "a": "metro", "b": "metro-plus"})
        left, right = (self.current()["sides"][side]["values"] for side in "AB")
        for key, value in features.PROFILE_EXTRAS["metro-plus"].items():
            self.assertEqual((left[key], right[key]), (features.ROWS[key]["default"], value), key)
        self.assertEqual((left["sharp"], right["sharp"]), ("0.4", "1"))

    def test_the_sharpness_is_the_graphics_pages_own_rule(self):
        # What the page writes when a profile is chosen there, for every profile and from every one of these settings.
        plus = {**METRO, "profile": "metro-plus", "sharp": "1", **features.PROFILE_EXTRAS["metro-plus"]}
        for number, saved in enumerate((METRO, plus, dict(METRO, profile="clear", sharp="0.5"), dict(METRO, sharp="0.6"))):
            record = self.package(f"p{number}", settings=saved)
            facts = compare.facts_of(self.ctx, record)
            runtimes._activate(self.ctx, {"id": record["id"]})
            before = self.file_bytes(record)
            for profile in facts["profiles"]:
                if profile == saved["profile"]:
                    continue
                with self.subTest(saved=saved["profile"], sharp=saved["sharp"], chosen=profile):
                    given = compare.with_profile(runtimes, compare.source_settings(self.ctx, record["path"]), profile, facts)
                    written = runtimes._ve_settings(self.ctx, {"profile": profile}, force=True)["values"]
                    self.assertEqual(given["sharp"], written["sharp"])
                    self.assertEqual(given["scale"], saved["scale"], "the rest stays the same on both sides")
                with open(self.settings_file(record), "wb") as f:
                    f.write(before)

    def test_a_script_without_the_value_keeps_the_old_one_and_the_page_says_it_is_softer(self):
        with open(os.path.join(fixtures.PACKAGE, "bin", "launch.ps1"), encoding="utf-8-sig") as f:
            script = f.read()
        self.assertIn("|0.6|0.8|1'", script)
        a = self.package("one", script=script.replace("|0.6|0.8|1'", "|0.6'"))
        compare.new(self.ctx, {"kind": "profiles", "runtime": a["id"], "a": "metro", "b": "metro-plus"})
        self.assertEqual([self.current()["sides"][side]["values"]["sharp"] for side in "AB"], ["0.4", "0.4"])
        self.assertIn("At the same number RCAS is softer than NIS", self.notes())

    def test_two_runtimes_keep_one_sharpness_and_their_filters_are_told(self):
        with open(os.path.join(fixtures.PACKAGE, "bin", "launch.ps1"), encoding="utf-8-sig") as f:
            script = f.read()
        row = next(line for line in script.splitlines() if "key = 'upscaler_sharpener'" in line)
        a = self.package("a")
        b = self.package("b", script=script.replace(row, row.replace("default = 'nis'", "default = 'rcas'")))
        self.prepare(a, b)
        self.assertEqual([self.current()["sides"][side]["values"]["sharp"] for side in "AB"], ["0.4", "0.4"])
        self.assertIn("has 0.4 (NIS)", self.notes())
        self.assertIn("has 0.4 (RCAS). At the same number RCAS is softer than NIS.", self.notes())
        # Alike on both: not a word of it.
        c = self.package("c")
        self.prepare(a, c)
        self.assertNotIn("sharp", self.notes().lower())

    def test_a_profiles_own_scale_is_not_taken(self):
        a = self.package("one")
        compare.new(self.ctx, {"kind": "profiles", "runtime": a["id"], "a": "metro", "b": "performance"})
        self.assertEqual({own["values"]["scale"] for own in self.current()["sides"].values()}, {"0.667"})
        self.assertIn("0.5", " ".join(note["text"] for note in compare.state(self.ctx, {})["current"]["notes"]))

    def test_mistakes_are_refused(self):
        a = self.package("a")
        b = self.package("b", settings=dict(METRO, scale="0.9"))
        self.refused(lambda: self.prepare(a, a), "two different sides")
        self.refused(lambda: compare.new(self.ctx, {"kind": "runtimes", "a": a["id"], "b": "no-such"}), "No such runtime", status=404)
        self.refused(lambda: self.prepare(a, b, settings_from="B"), "scale = 0.9", status=409)
        with open(self.settings_file(b), "w", encoding="utf-8") as f:
            f.write("{ not json")
        self.refused(lambda: self.prepare(a, b), "cannot be read", status=409)

    def test_the_players_own_lines_and_saves_are_told(self):
        a = self.package("a", user_env="COGNAC_SUBRENDER_WORKERS=6\n")
        b = self.package("b")
        os.makedirs(os.path.join(a["path"], "data", "7952987A", "saves", "user"))
        with open(os.path.join(b["path"], "options.ini"), "w", encoding="utf-8") as f:
            f.write("stream_budget = 2000   ; MB\n")
        notes = [note["text"] for note in self.prepare(a, b)["current"]["notes"]]
        self.assertTrue(any("COGNAC_SUBRENDER_WORKERS: A = 6, B = —" in text for text in notes), notes)
        self.assertTrue(any("stream_budget: A = default, B = 2000" in text for text in notes), notes)
        self.assertTrue(any("Runtime B has no saves" in text for text in notes), notes)


class Starts(Case):
    def pair(self) -> tuple[dict, dict]:
        a, b = self.package("a"), self.package("b", settings=dict(METRO, profile="clear", scale="0.5"))
        self.prepare(a, b)
        return a, b

    def test_the_preview_shows_the_command_and_writes_nothing(self):
        a, b = self.pair()
        before = self.file_bytes(b), runtimes.active(self.ctx)["id"]
        self.ctx.can_run = False
        answer = compare.start(self.ctx, {"side": "B"})
        self.assertTrue(answer["preview"])
        own = self.current()["sides"]["B"]
        words = answer["would_run"]
        self.assertEqual(words[words.index("-File") + 1], os.path.join(b["path"], "bin", "launch.ps1"))
        self.assertEqual(words[words.index("-Label") + 1], own["label"])
        self.assertIn("-SeriesS", words)
        self.assertEqual((answer["settings"], answer["writes"]), (own["values"], self.settings_file(b)))
        self.assertEqual((self.file_bytes(b), runtimes.active(self.ctx)["id"]), before)
        self.assertEqual((self.spawned, self.current()["starts"]), ([], []))

    def test_the_preview_is_the_command_of_the_start(self):
        a = self.package("old", old=True, settings=dict(METRO, console="series-x"))
        b = self.package("new", settings=dict(METRO, texture_detail="2"))
        self.prepare(a, b, settings_from="B")
        self.ctx.can_run = False
        planned = compare.start(self.ctx, {"side": "A"})["would_run"]
        self.assertIn("COGNAC_TEXTURE_DETAIL=2", planned[planned.index("-Set") + 1])
        self.ctx.can_run = True
        compare.start(self.ctx, {"side": "A"})
        self.assertEqual(self.spawned[0]["command"], planned)

    def test_a_start_borrows_the_settings_and_gives_them_back(self):
        a = self.package("a")
        odd = b'\xef\xbb\xbf{\r\n  "profile": "clear",\r\n' + json.dumps(METRO).encode()[len('{"profile": "metro",'):-1] + b',\r\n  "my_own_key": 5\r\n}\r\n'
        b = self.package("b", settings=odd)
        self.prepare(a, b)
        answer = compare.start(self.ctx, {"side": "B"})
        self.assertTrue(answer["started"])
        self.assertEqual(len(self.spawned), 1)
        start = self.spawned[0]
        self.assertEqual((start["file"], start["active"]), (METRO, b["id"]))            # what the script would read
        self.assertEqual(start["command"][start["command"].index("-Label") + 1], answer["label"])
        self.assertEqual(compare.state(self.ctx, {})["running"], "B")
        self.refused(lambda: compare.start(self.ctx, {"side": "A"}), "running", status=409)
        self.session("B", time.strftime("%H-%M-%S"))
        start["process"].end()
        self.wait_idle()
        self.assertEqual(self.file_bytes(b), odd)                                       # byte for byte
        self.assertEqual(runtimes.active(self.ctx)["id"], a["id"])
        self.assertIsNone(compare._load(self.ctx)["touched"])
        self.assertIsNone(compare.state(self.ctx, {})["running"])

    def test_a_refused_start_changes_nothing(self):
        a, b = self.pair()
        before = self.file_bytes(b)
        runner.SUP.hooks.spawn = self._no_spawn
        self.refused(lambda: compare.start(self.ctx, {"side": "B"}), status=500)
        self.assertEqual((self.file_bytes(b), runtimes.active(self.ctx)["id"]), (before, a["id"]))
        self.ctx.update_settings(game_dir=os.path.join(self.tmp, "gone"))
        self.refused(lambda: compare.start(self.ctx, {"side": "B"}), "does not exist")
        self.assertEqual((self.file_bytes(b), runtimes.active(self.ctx)["id"]), (before, a["id"]))
        data = compare._load(self.ctx)
        self.assertEqual((data["touched"], data["current"]["starts"]), (None, []))

    @staticmethod
    def _no_spawn(command, cwd, env=None):
        raise FileNotFoundError(2, "no such program", command[0])

    def test_what_the_player_changes_meanwhile_stays(self):
        a, b = self.pair()
        compare.start(self.ctx, {"side": "B"})
        # The Graphics page writes every key it knows, with the one that was changed.
        with open(self.settings_file(b), "w", encoding="utf-8") as f:
            json.dump({**runtimes._VE_DEFAULTS, **METRO, "sharp": "0.5"}, f)
        self.spawned[0]["process"].end()
        self.wait_idle()
        now = json.loads(self.file_bytes(b))
        self.assertEqual(now, dict(METRO, profile="clear", scale="0.5", sharp="0.5"))

    def test_a_file_spoiled_meanwhile_is_left_with_the_earlier_one_beside_it(self):
        a, b = self.pair()
        before = self.file_bytes(b)
        compare.start(self.ctx, {"side": "B"})
        with open(self.settings_file(b), "w", encoding="utf-8") as f:
            f.write("{ broken")
        self.spawned[0]["process"].end()
        self.wait_idle()
        self.assertEqual(self.file_bytes(b), b"{ broken")
        kept = [name for name in os.listdir(b["path"]) if ".before-comparison-" in name]
        self.assertEqual(len(kept), 1)
        with open(os.path.join(b["path"], kept[0]), "rb") as f:
            self.assertEqual(f.read(), before)

    def power_cut(self) -> tuple[dict, dict, bytes]:
        a, b = self.pair()
        before = self.file_bytes(b)
        data = compare._load(self.ctx)
        own = data["current"]["sides"]["B"]
        wrote = (common.to_json(own["values"], indent=2) + "\n").encode()
        data["touched"] = {"comparison": data["current"]["id"], "side": "B", "at": time.time(), "runtime": b["id"], "root": b["path"],
                           "name": "b", "active": a["id"], "before": base64.b64encode(before).decode(),
                           "wrote": compare.hashlib.sha256(wrote).hexdigest(), "values": own["values"]}
        compare._save(self.ctx, data)
        with open(self.settings_file(b), "wb") as f:
            f.write(wrote)
        runtimes._activate(self.ctx, {"id": b["id"]})
        return a, b, before

    def test_after_a_power_cut_the_next_start_of_the_launcher_gives_them_back(self):
        a, b, before = self.power_cut()
        self.assertEqual(compare.state(self.ctx, {})["left_changed"]["side"], "B")
        waited, running = [], [True, True, False]
        self.ctx._other_run = lambda: running.pop(0) if running else False              # the game still runs twice
        compare.recover(self.ctx, waited.append)
        self.assertEqual(waited, [compare.RECOVER_EVERY_S] * 2)
        self.assertEqual((self.file_bytes(b), runtimes.active(self.ctx)["id"]), (before, a["id"]))
        self.assertIsNone(compare.state(self.ctx, {})["left_changed"])
        compare.recover(self.ctx, waited.append)                                        # nothing left to do
        self.assertEqual(len(waited), 2)

    def test_the_launcher_asks_for_it_at_its_start_and_never_in_preview(self):
        _a, b, before = self.power_cut()
        self.ctx.can_run = False
        maintenance.start(self.ctx)
        time.sleep(0.05)
        self.assertNotEqual(self.file_bytes(b), before)
        self.ctx.can_run = True
        maintenance.start(self.ctx)
        for _ in range(200):
            if compare._load(self.ctx)["touched"] is None:
                break
            time.sleep(0.01)
        self.assertEqual(self.file_bytes(b), before)

    def test_a_file_that_cannot_be_written_is_told_and_tried_again(self):
        _a, b, before = self.power_cut()
        def in_use(path, _data):
            raise PermissionError(13, "in use", path)
        real, compare._write_bytes = compare._write_bytes, in_use
        try:
            with contextlib.redirect_stderr(io.StringIO()):
                answer = compare.give_back(self.ctx)
        finally:
            compare._write_bytes = real
        self.assertFalse(answer["restored"])
        self.assertIn("could not be given back", answer["text"])
        self.assertIsNotNone(compare._load(self.ctx)["touched"])
        self.assertIn("as they were", compare.restore(self.ctx, {})["text"])
        self.assertEqual(self.file_bytes(b), before)

    @unittest.skipUnless(os.name == "nt", "a file Windows keeps open")
    def test_the_other_side_does_not_start_over_settings_that_are_not_back_yet(self):
        # Another program holds the settings file (it reads, and shares reading only) while side B ends: the file
        # keeps B's settings. Started then, side A took those for the player's own and his were lost.
        import ctypes
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.CreateFileW.restype = ctypes.c_void_p
        kernel.CreateFileW.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p,
                                       ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p]
        kernel.CloseHandle.argtypes = [ctypes.c_void_p]
        a = self.package("Cognac", settings=dict(METRO, cap="60", mips="2048", output="3840x2160"))
        before = self.file_bytes(a)
        compare.new(self.ctx, {"kind": "profiles", "runtime": a["id"], "a": "metro", "b": "quality"})
        compare.start(self.ctx, {"side": "B"})
        handle = kernel.CreateFileW(self.settings_file(a), 0x80000000, 1, None, 3, 0x80, None)    # GENERIC_READ, FILE_SHARE_READ
        self.assertNotIn(handle, (None, ctypes.c_void_p(-1).value), ctypes.get_last_error())
        try:
            with contextlib.redirect_stderr(io.StringIO()):
                self.spawned[-1]["process"].end()
                self.wait_idle()
                self.assertEqual(json.loads(self.file_bytes(a))["profile"], "quality", "held: side B's settings are still in it")
                with self.assertRaises(common.ApiError) as refused:
                    compare.start(self.ctx, {"side": "A"})
        finally:
            kernel.CloseHandle(handle)
        self.assertEqual(refused.exception.status, 409)
        self.assertIn("could not be given back", str(refused.exception.message))
        self.assertEqual(len(self.spawned), 1, "nothing was started")
        self.assertIsNotNone(compare._load(self.ctx)["touched"], "the player's own settings are still kept")
        compare.start(self.ctx, {"side": "A"})          # the file is free again: first his settings, then side A
        self.spawned[-1]["process"].end()
        self.wait_idle()
        self.assertEqual((self.file_bytes(a), compare._load(self.ctx)["touched"]), (before, None))

    def test_a_script_still_saving_its_session_is_waited_for(self):
        a, b = self.pair()
        lock = os.path.join(b["path"], "logs", "runtime.lock")
        os.makedirs(os.path.dirname(lock), exist_ok=True)
        self.assertFalse(compare.script_runs(b["path"]))
        with open(lock, "wb"):
            self.assertFalse(compare.script_runs(b["path"]))         # Python opens it shared: nobody holds it alone

    def test_a_test_folder_and_a_comparison_not_prepared_are_refused(self):
        self.refused(lambda: compare.start(self.ctx, {"side": "A"}), "Prepare a comparison first", status=409)
        self.pair()
        self.ctx.isolated = True
        self.refused(lambda: compare.start(self.ctx, {"side": "A"}), "Preview mode", status=409)
        self.assertEqual(self.spawned, [])

    def test_a_new_comparison_waits_for_the_game_and_keeps_the_old_one(self):
        a, b = self.pair()
        first = self.current()["id"]
        compare.start(self.ctx, {"side": "A"})
        self.refused(lambda: self.prepare(a, b), "has not ended", status=409)
        self.spawned[0]["process"].end()
        self.wait_idle()
        answer = compare.new(self.ctx, {"kind": "profiles", "runtime": a["id"], "a": "clear", "b": "metro"})
        self.assertEqual([item["id"] for item in answer["past"]], [first])
        self.assertTrue(answer["is_current"])
        old = compare.state(self.ctx, {"id": first})
        self.assertEqual((old["current"]["id"], old["is_current"]), (first, False))
        self.refused(lambda: compare.state(self.ctx, {"id": "ab-none"}), status=404)


@unittest.skipUnless(fixtures.can_start(), "needs Windows PowerShell and Python's venv launcher")
class WholeStart(Case):
    def test_the_shipped_script_runs_with_the_sides_settings_and_keeps_the_named_session(self):
        a = self.package("a", runnable=True)
        b = self.package("b", runnable=True, settings=dict(METRO, profile="clear", scale="0.5"))
        before = self.file_bytes(b)
        self.prepare(a, b)
        processes, hooks = [], runner.Hooks(core)

        def spawn(command, cwd, env=None):
            processes.append(hooks.spawn(command, cwd, env))
            self.addCleanup(processes[0].stdout.close)
            return processes[0]
        runner.SUP.hooks.spawn = spawn
        label = compare.start(self.ctx, {"side": "B"})["label"]
        deadline = time.time() + 120
        while not runner.SUP.run.settled and time.time() < deadline:
            time.sleep(0.05)
        self.assertTrue(runner.SUP.run.settled)
        folders = compare.session_folders(b["path"], label)
        self.assertEqual(len(folders), 1)
        with open(os.path.join(folders[0], "cognac-settings.json"), encoding="utf-8-sig") as f:
            self.assertEqual(json.load(f), METRO)               # what the script read
        switches = ab.switches(compare.pathlib.Path(folders[0]))
        self.assertEqual((switches["UPSCALER_SCALE"], switches["DLSS_PRESET"]), ("0.667", "K"))
        self.assertEqual((self.file_bytes(b), runtimes.active(self.ctx)["id"]), (before, a["id"]))
        found = self.results()
        self.assertEqual(found["lost"], [])
        self.assertEqual([(s["code"], s["state"]) for s in found["sessions"]], [("B1", "broken")])      # no game, no frames
        self.assertIn("no frames.csv", str(found["sessions"][0]["why"]))


class Results(Case):
    def setUp(self):
        super().setUp()
        self.a, self.b = self.package("a"), self.package("b")
        self.prepare(self.a, self.b)

    def row(self, found: dict, key: str, scene: str = "world") -> dict:
        return next(row for row in found["tables"][scene] if row["key"] == key)

    def test_one_session_a_side_shows_figures_and_no_verdict(self):
        first, second = self.session("A", "10-00-00", interval_ms=50.0), self.session("B", "10-10-00", interval_ms=40.0)
        found = self.results()
        self.assertEqual([(s["code"], s["session"], s["state"]) for s in found["sessions"]],
                         [("A1", os.path.basename(first), "ok"), ("B1", os.path.basename(second), "ok")])
        for scene in ("world", "dense"):
            fps = self.row(found, "fps", scene)
            self.assertAlmostEqual(fps["a"]["median"], 20.0)
            self.assertAlmostEqual(fps["b"]["median"], 25.0)
            self.assertEqual((fps["a"]["sessions"], fps["b"]["sessions"]), (["A1"], ["B1"]))
            self.assertAlmostEqual(fps["delta"], 5.0)
            self.assertIsNone(fps["verdict"])
        self.assertTrue(found["comparable"])
        self.assertIn("too few for a conclusion", str(found["headline"]["text"]))
        self.assertEqual({row["key"] for row in found["tables"]["world"]}, {"fps", "low1", "p95", "p99", "over100", "over250"})

    def test_three_sessions_a_side_give_a_verdict(self):
        for i, (left, right) in enumerate(((60.0, 48.0), (61.0, 47.5), (62.0, 49.0))):
            self.session("A", f"10-{i}0-00", interval_ms=left, hitches=4)
            self.session("B", f"10-{i}5-00", interval_ms=right)
        found = self.results()
        fps = self.row(found, "fps")
        self.assertEqual((str(fps["verdict"]), fps["tone"]), ("better", "ok"))
        self.assertEqual(fps["a"]["sessions"], ["A1", "A2", "A3"])
        self.assertLess(fps["a"]["low"], fps["a"]["high"])
        self.assertEqual(str(self.row(found, "over250")["verdict"]), "better")       # fewer is better there
        self.assertEqual(found["headline"]["kind"], "ok")
        self.assertIn("B is faster", str(found["headline"]["text"]))
        self.assertFalse(any("To confirm" in str(text) for text in found["remarks"]))

    def test_a_difference_within_the_spread_is_no_gain(self):
        for i, (left, right) in enumerate(((60.0, 59.0), (64.0, 62.0))):
            self.session("A", f"10-{i}0-00", interval_ms=left)
            self.session("B", f"10-{i}5-00", interval_ms=right)
        found = self.results()
        self.assertEqual(str(self.row(found, "fps")["verdict"]), "within the spread")
        self.assertIn("no gain is shown", str(found["headline"]["text"]))
        self.assertTrue(any("To confirm" in str(text) for text in found["remarks"]))

    def test_a_difference_the_figures_do_not_show_is_none(self):
        for i, (left, right) in enumerate(((50.00, 50.04), (50.01, 50.05))):
            self.session("A", f"10-{i}0-00", interval_ms=left)
            self.session("B", f"10-{i}5-00", interval_ms=right)
        fps = self.row(self.results(), "fps")
        self.assertEqual(round(fps["delta"], 1), 0.0)
        self.assertLess(fps["b"]["high"], fps["a"]["low"])          # apart, but by a hundredth of a frame
        self.assertEqual((str(fps["verdict"]), fps["tone"]), ("within the spread", None))

    def test_other_picture_settings_are_not_compared(self):
        for i in range(2):
            self.session("A", f"10-{i}0-00", interval_ms=60.0)
            self.session("B", f"10-{i}5-00", interval_ms=40.0, switches=SWITCHES.replace("0.667", "0.5"))
        found = self.results()
        self.assertFalse(found["comparable"])
        self.assertEqual(found["headline"]["kind"], "bad")
        self.assertEqual(found["differences"]["picture"],
                         ["Render scale (UPSCALER_SCALE): A1 = 0.667, A2 = 0.667, B1 = 0.5, B2 = 0.5"])
        for scene in ("world", "dense"):
            for row in found["tables"][scene]:
                self.assertEqual((row["delta"], row["verdict"]), (None, None))      # the figures stay, side by side
                self.assertIsNotNone(row["a"])

    def test_the_options_file_of_the_sessions_counts_as_picture(self):
        self.session("A", "10-00-00")
        self.session("B", "10-10-00", options="lighting_quality = high\npipeline_prewarm = 1024\n")
        found = self.results()
        self.assertEqual(found["differences"]["picture"], ["options.ini, lighting_quality: A1 = medium, B1 = high"])
        self.assertEqual(found["differences"]["other"], ["options.ini, pipeline_prewarm: A1 = not set, B1 = 1024"])
        self.assertFalse(found["comparable"])

    def test_a_switch_taken_away_is_one_never_set(self):
        self.session("A", "10-00-00", switches=SWITCHES + " COGNAC_CITY_DETAIL=1 COGNAC_CITY_DETAIL=")
        self.session("B", "10-10-00")
        self.assertTrue(self.results()["comparable"])
        self.session("B", "10-20-00", switches=SWITCHES + " COGNAC_CITY_DETAIL=1")
        self.assertIn("CITY_DETAIL", " ".join(self.results()["differences"]["picture"]))

    def test_a_crash_is_shown_and_not_counted(self):
        self.session("A", "10-00-00", exit_code=-1073741819)
        self.session("A", "10-05-00")
        broken = self.session("B", "10-10-00")
        with open(os.path.join(broken, "frames.csv"), "w", encoding="utf-8") as f:
            f.write("")
        self.session("B", "10-15-00")
        found = self.results()
        self.assertEqual([(s["code"], s["state"], s["counted"]) for s in found["sessions"]],
                         [("A1", "crashed", False), ("A2", "ok", True), ("B1", "broken", False), ("B2", "ok", True)])
        self.assertEqual(found["counts"], {"A": 1, "B": 1})
        self.assertEqual(self.row(found, "fps")["a"]["sessions"], ["A2"])
        self.assertIn("empty", str(found["sessions"][2]["why"]))

    def test_a_session_can_be_left_out_and_taken_back(self):
        name = os.path.basename(self.session("A", "10-00-00", interval_ms=90.0))
        self.session("A", "10-05-00")
        self.session("B", "10-10-00")
        found = compare.skip(self.ctx, {"session": name, "skip": True})["current"]["results"]
        self.assertEqual((found["sessions"][0]["state"], found["counts"]), ("skipped", {"A": 1, "B": 1}))
        self.assertAlmostEqual(self.row(found, "fps")["a"]["median"], 20.0)
        found = compare.skip(self.ctx, {"session": name, "skip": False})["current"]["results"]
        self.assertEqual(found["counts"], {"A": 2, "B": 1})
        self.refused(lambda: compare.skip(self.ctx, {"session": "..\\x"}), status=404)

    def test_the_page_names_each_runtimes_profile(self):
        for runtime in compare.state(self.ctx, {})["runtimes"]:
            self.assertEqual((runtime["profile"], runtime["profile_name"]), ("metro", compare.profile_name("metro")))

    def test_the_order_of_the_starts_is_a_b_b_a(self):
        order = []
        for turn in range(8):
            order.append(self.results()["next"])
            self.session(order[-1], f"10-{turn * 5:02d}-00", seconds=20)
        self.assertEqual("".join(order), "ABBAABBA")

    def test_a_start_that_left_no_session_is_named(self):
        compare.start(self.ctx, {"side": "A"})
        self.assertEqual(self.results()["lost"], [])                # it runs
        self.spawned[0]["process"].end(1)
        self.wait_idle()
        self.assertEqual([item["side"] for item in self.results()["lost"]], ["A"])

    def test_short_sessions_and_one_program_on_both_sides_are_told(self):
        self.session("A", "10-00-00", seconds=60)
        self.session("B", "10-10-00")
        found = self.results()
        self.assertEqual([s["short"] for s in found["sessions"]], [True, False])
        text = " ".join(str(line) for line in found["remarks"])
        self.assertIn("Shorter than 2.5 minutes in the world: A1", text)
        self.assertIn("the same Cognac.exe", text)

    def test_the_profile_files_are_compared_when_a_session_keeps_no_options(self):
        preset = os.path.join(self.b["path"], "tools", "presets", "settings-metro.ini")
        with open(preset, "a", encoding="utf-8") as f:
            f.write("\nlighting_quality = ultra\npipeline_prewarm = 512\n")
        answer = self.prepare(self.a, self.b)
        self.assertTrue(any("will not be compared" in note["text"] for note in answer["current"]["notes"]))
        self.session("A", "10-00-00", options=None)
        self.session("B", "10-10-00")
        found = self.results()
        self.assertFalse(found["comparable"])
        self.assertTrue(any("lighting_quality" in line and "B = ultra" in line for line in found["differences"]["picture"]))
        self.assertTrue(any("pipeline_prewarm" in line for line in found["differences"]["other"]))

    def test_two_profiles_are_compared_and_their_rows_listed(self):
        compare.new(self.ctx, {"kind": "profiles", "runtime": self.a["id"], "a": "metro", "b": "metro-plus"})
        sharper = SWITCHES.replace("COGNAC_SHARPENING=0.4", "COGNAC_SHARPENING=1")
        self.assertNotEqual(sharper, SWITCHES)
        for i in range(2):
            self.session("A", f"10-{i}0-00", interval_ms=50.0)
            self.session("B", f"10-{i}5-00", interval_ms=60.0, options="lighting_quality = medium\nanisotropy_all = on\n",
                         switches=sharper)
        found = self.results()
        self.assertTrue(found["comparable"], found["differences"])
        self.assertEqual(found["differences"]["picture"], [])
        # Each side's own sharpness is part of the two profiles, and both values stay in the result.
        self.assertIn("Sharpness (SHARPENING): A1 = 0.4", found["differences"]["profile"][0])
        self.assertIn("B1 = 1", found["differences"]["profile"][0])
        self.assertIn("anisotropy_all", found["differences"]["profile"][1])
        self.assertEqual(str(self.row(found, "fps")["verdict"]), "worse")
        # The settings both were given do have to match.
        self.session("B", "10-30-00", switches=sharper.replace("COGNAC_DLSS_PRESET=K", "COGNAC_DLSS_PRESET=E"))
        self.assertFalse(self.results()["comparable"])

    def test_a_session_of_a_profile_with_another_sharpness_is_not_compared(self):
        compare.new(self.ctx, {"kind": "profiles", "runtime": self.a["id"], "a": "metro", "b": "metro-plus"})
        self.session("A", "10-00-00")
        self.session("B", "10-10-00")                           # ran with 0.4: not the sharpness Metro+ was given
        found = self.results()
        self.assertFalse(found["comparable"])
        self.assertEqual(found["differences"]["picture"], ["Sharpness (SHARPENING): A1 = 0.4, B1 = 0.4 (prepared: A = 0.4, B = 1)"])

    def test_the_answer_is_json_in_both_languages(self):
        self.session("A", "10-00-00")
        self.session("B", "10-10-00", exit_code=3)
        for language in ("en", "ru"):
            common.set_language(language)
            try:
                text = common.to_json(common.localize(compare.state(self.ctx, {})))
            finally:
                common.set_language("en")
            self.assertIn("A1", text)


class LastSession(Case):
    def test_another_runtime_has_none(self):
        self.assertEqual(compare.last_session(self.ctx), {"active": False})

    def test_the_newest_session_and_its_hitches(self):
        a = self.package("a")
        runs = os.path.join(a["path"], "logs", "runs")
        self.assertFalse(compare.last_session(self.ctx)["found"])
        write_session(os.path.join(runs, "2026-12-14_10-00-00_cognac-play"), interval_ms=33.0)
        write_session(os.path.join(runs, "2026-12-15_10-00-00_cognac-play"), interval_ms=80.0, hitches=3)
        os.makedirs(os.path.join(runs, "2026-12-15_11-00-00_cognac-prewarm"))       # a preparation measures nothing
        found = compare.last_session(self.ctx)
        self.assertEqual((found["found"], found["name"], found["exit"]), (True, "2026-12-15_10-00-00_cognac-play", 0))
        world = found["scenes"]["world"]["hitches"]
        self.assertEqual((world["median"], world["limit"], world["count"]), (80.0, 160.0, 3))

    def test_frames_of_a_start_that_saved_no_session(self):
        a = self.package("a")
        runs = os.path.join(a["path"], "logs", "runs")
        session = write_session(os.path.join(runs, "2026-12-15_10-00-00_cognac-play"))
        loose = os.path.join(a["path"], "logs", "frames.csv")
        shutil.copy2(os.path.join(session, "frames.csv"), loose)                    # as the script leaves it: the same
        self.assertEqual(compare.last_session(self.ctx)["name"], "2026-12-15_10-00-00_cognac-play")
        os.utime(loose, (time.time() + 60, time.time() + 60))
        found = compare.last_session(self.ctx)
        self.assertEqual((found["name"], found["exit"]), ("logs\\frames.csv", None))
        self.assertIsNotNone(found["scenes"])

    def test_a_crashed_session_says_so_and_keeps_its_figures(self):
        a = self.package("a")
        write_session(os.path.join(a["path"], "logs", "runs", "2026-12-15_10-00-00_cognac-play"), exit_code=-1073741819)
        found = compare.last_session(self.ctx)
        self.assertIn("0xC0000005", str(found["exit_text"]))
        self.assertIsNotNone(found["scenes"])


class SessionName(Case):
    """backend/runner.py: `label` and `safe` reach the runtime's adapter, and `after` is called once at the end."""

    def test_the_label_and_the_safe_start_reach_the_command(self):
        self.package("a")
        self.ctx.can_run = False
        words = runner.SUP.play({"label": "my-route.1"})["would_run"]
        self.assertEqual(words[words.index("-Label") + 1], "my-route.1")
        plain = runner.SUP.play({})["would_run"]
        self.assertEqual(plain[plain.index("-Label") + 1], "cognac-play")
        self.assertNotIn("COGNAC_SAFE_MODE=1", " ".join(plain))
        safe = runner.SUP.play({"safe": True})["would_run"]
        self.assertTrue("-SafeMode" in safe or "COGNAC_SAFE_MODE=1" in " ".join(safe), safe)

    def test_a_name_the_script_would_not_take_is_refused(self):
        self.package("a")
        for label in ("два слова", "a b", "x" * 41, "..\\up", "a;b"):
            with self.subTest(label):
                self.refused(lambda: runner.SUP.play({"label": label}), status=400)
        self.assertEqual(self.spawned, [])

    def test_after_is_called_once_when_the_start_has_ended(self):
        self.package("a")
        ended = []
        runner.play(self.ctx, {}, after=lambda run: ended.append(run.active))
        self.assertEqual(ended, [])
        self.spawned[0]["process"].end()
        self.wait_idle()
        self.assertEqual(ended, [False])

    def test_a_mistake_in_after_does_not_lose_the_end(self):
        self.package("a")
        runner.play(self.ctx, {}, after=lambda run: 1 / 0)
        with contextlib.redirect_stderr(io.StringIO()) as said:
            self.spawned[0]["process"].end()
            self.wait_idle()
        self.assertIn("ZeroDivisionError", said.getvalue())
        self.assertFalse(runner.SUP.busy())


class Routes(Case):
    def test_the_page_reaches_every_one_of_them(self):
        found = maintenance.routes(self.ctx)
        for method, path in (("GET", "compare"), ("POST", "compare/new"), ("POST", "compare/start"), ("POST", "compare/skip"),
                             ("POST", "compare/restore"), ("GET", "last-session")):
            self.assertIn((method, "/api/maintenance/" + path), found)
        self.assertEqual(found[("GET", "/api/maintenance/compare")]({})["current"], None)
        self.assertEqual(found[("POST", "/api/maintenance/compare/restore")]({})["text"], None)
        self.assertEqual(found[("GET", "/api/maintenance/last-session")]({}), {"active": False})

    def test_a_reset_of_the_launchers_settings_keeps_the_comparisons(self):
        self.assertIn(compare.FILE, maintenance.HISTORY_FILES)

    def test_the_release_ships_both_tools(self):
        path = os.path.join(REPO, "tools", "build_release.py")
        if not os.path.isfile(path):
            self.skipTest("no release builder in this tree")
        with open(path, encoding="utf-8") as f:
            text = f.read()
        for name in ("tools/compare_ab.py", "tools/analyze_frames.py"):
            self.assertIn(f'"{name}"', text)


if __name__ == "__main__":
    unittest.main(verbosity=1)
