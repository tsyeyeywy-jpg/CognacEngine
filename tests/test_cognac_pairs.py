#!/usr/bin/env python3
"""This launcher with the runtime packages it will stand beside: the released 1.4.0.0 package (the stable release is
launcher 1.5.0 with exactly that package) and Cognac Next's.

    python -I tests/test_cognac_pairs.py

The 1.4.0.0 package's own files (bin\\launch.ps1, tools\\presets, cognac-settings.json) are taken from this repository's
history: `git archive 4d34859 runtime-src/package` (the commit that package was built from), or from the folder the
variable COGNAC_PACKAGE_1400 names. Without either the tests of that package are skipped. Cognac Next's are
runtime-next\\package of this tree (skipped when the folder is not there). In both, Cognac.exe is the stand-in of
launcher/cognac/tools/fixtures.py that writes down what it was given: the game is never started, and no runtime.

Covered, for the 1.4.0.0 package: the pages offer only what its script takes (no sharpness 0.8 or 1, no Metro+, frame
generation off or 2x, no switch that needs a line of the options file), a value of a newer package is refused; PLAY,
the tuning page's «Применить» and the safe start all start it (the script accepts every argument and every value
the launcher gives it), the owner's 2K mode reaches the runtime, the settings file keeps its 22 keys, and the City
Detail filter that script forces for Metro is taken away for the start. For Cognac Next: listed under its own name
with the experimental mark, its own switches (the title's async compute among them), PLAY and the safe start
through its own script.
"""
from __future__ import annotations

import importlib.util
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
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
hardware = load("cognac_hardware", os.path.join(BACKEND, "hardware.py"))
tuning = load("cognac_tuning", os.path.join(BACKEND, "tuning.py"))
fixtures = load("cognac_fixtures", os.path.join(COGNAC, "tools", "fixtures.py"))
features = runtimes.features
core = common.load_core()
common.set_language("en")

OLD_COMMIT = "4d34859"          # the source the 1.4.0.0 runtime package was built from
NEXT = os.path.join(REPO, "runtime-next", "package")
LIBRARIES = ("dlss\\nvngx_dlss.dll", "fsr\\amd_fidelityfx_loader_dx12.dll")
# The mode the owner's reference PC must get (RTX 3060 12 GB, 1440p, «Качество»).
REFERENCE = {"COGNAC_RESOLUTION": "2560x1440", "COGNAC_UPSCALER": "dlss", "COGNAC_UPSCALER_SCALE": "0.667",
             "COGNAC_DLSS_PRESET": "K", "COGNAC_SHARPENING": "0.4", "COGNAC_ANISOTROPY": "16x",
             "COGNAC_FRAME_GENERATION": "off"}
_kept: dict = {}


def old_source() -> tuple[str | None, str]:
    """(the folder of the 1.4.0.0 package's source, "") or (None, why it is not to be had)."""
    if "old" in _kept:
        return _kept["old"]
    named = os.environ.get("COGNAC_PACKAGE_1400")
    if named and os.path.isfile(os.path.join(named, "bin", "launch.ps1")):
        _kept["old"] = (named, "")
        return _kept["old"]
    try:
        done = subprocess.run(["git", "-C", REPO, "archive", OLD_COMMIT, "runtime-src/package"], capture_output=True,
                              timeout=60, stdin=subprocess.DEVNULL)
    except (OSError, subprocess.SubprocessError) as err:
        _kept["old"] = (None, f"git is not to be run here ({type(err).__name__}) and COGNAC_PACKAGE_1400 names no package")
        return _kept["old"]
    if done.returncode != 0 or not done.stdout:
        _kept["old"] = (None, f"commit {OLD_COMMIT} is not in this repository and COGNAC_PACKAGE_1400 names no package")
        return _kept["old"]
    folder = tempfile.mkdtemp(prefix="cognac-1400-")
    _kept["made"] = folder
    with tarfile.open(fileobj=io.BytesIO(done.stdout)) as tar:
        tar.extractall(folder, filter="data")
    _kept["old"] = (os.path.join(folder, "runtime-src", "package"), "")
    return _kept["old"]


def tearDownModule():
    if _kept.get("made"):
        shutil.rmtree(_kept["made"], ignore_errors=True)


class Case(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac pairs Тест ")
        self.game = fixtures.fake_game(os.path.join(self.tmp, "Игра"))
        self.count = 0
        hardware._log_cache.clear()

    def tearDown(self):
        for _ in range(40):
            shutil.rmtree(self.tmp, ignore_errors=True)
            if not os.path.exists(self.tmp):
                break
            time.sleep(0.05)

    def make(self, source: str, pc: str = "rtx3060", **kw):
        """(ctx, root): a launcher of its own settings folder with a package made of `source` active."""
        self.count += 1
        root = fixtures.fake_package(os.path.join(self.tmp, f"runtime {self.count}"), source=source, files=LIBRARIES, **kw)
        ctx = common.Context(repo=os.path.join(self.tmp, "app"), settings_dir=os.path.join(self.tmp, f"settings {self.count}"),
                             can_run=False, core=core)
        os.makedirs(ctx.repo, exist_ok=True)
        ctx.update_settings(game_dir=self.game)
        ctx.modules.update(runtimes=runtimes, hardware=hardware, tuning=tuning)
        ctx.hardware_fixture = fixtures.fixture(pc)
        records = runtimes.identify(root)
        self.assertEqual(records[0]["status"], "supported", records[0].get("problems"))
        runtimes.remember(ctx, records, "test", activate=True)
        return ctx, root

    def on_disk(self, root: str) -> dict:
        with open(os.path.join(root, "cognac-settings.json"), encoding="utf-8-sig") as f:
            return json.load(f)

    def started(self, plan: dict, root: str) -> dict:
        found = fixtures.run_start(plan["argv"], root, self.game)
        self.assertEqual((found["code"], found["started"]), (0, True), found["err"] or found["out"])
        return found


class TheReleasedPackage(Case):
    """Launcher 1.5.0 with the runtime package 1.4.0.0."""

    def setUp(self):
        super().setUp()
        self.source, why = old_source()
        if self.source is None:
            self.skipTest(why)
        with open(os.path.join(self.source, "bin", "launch.ps1"), encoding="utf-8") as f:
            self.script = f.read()

    def test_it_is_that_package(self):
        listed = features.script_allowed(self.script)
        self.assertEqual(listed["sharp"], ["0", "0.2", "0.3", "0.4", "0.5", "0.6"])
        self.assertEqual(listed["fg"], ["off", "2x"])
        self.assertNotIn("metro-plus", listed["profile"])
        self.assertEqual((features.script_keys(self.script), features.script_safe(self.script), features.script_same(self.script)),
                         (set(), False, False))
        self.assertTrue(features.forces_city_detail(self.script))
        self.assertFalse(os.path.exists(os.path.join(self.source, "cognac-features.json")))

    def test_the_pages_offer_only_what_its_script_takes(self):
        ctx, root = self.make(self.source)
        found = runtimes._ve_settings(ctx)
        self.assertEqual(found["choices"]["sharp"], ["0", "0.2", "0.3", "0.4", "0.5", "0.6"])
        self.assertEqual(found["choices"]["fg"], ["off", "2x"])
        self.assertNotIn("metro-plus", found["choices"]["profile"])
        self.assertEqual((found["features"], found["sharp_note"], found["sharp_offer"]), ([], None, None))
        self.assertEqual([row["key"] for row in found["optional"] if row["available"]],
                         ["detail", "texture_detail", "native_math", "fg", "fg_gen"])
        for row in found["optional"]:
            if not row["available"]:
                self.assertTrue(row["reason"], row["key"])
        before = self.on_disk(root)
        for patch, status in (({"sharp": "1"}, 400), ({"sharp": "0.8"}, 400), ({"profile": "metro-plus"}, 400),
                              ({"fg": "4x"}, 400), ({"frame_warp": "1"}, 409), ({"shadow_blocks_fix": "1"}, 409),
                              ({"layer_mips_off_thread": "on"}, 409), ({"reflex": "on"}, 409)):
            with self.assertRaises(common.ApiError) as refused:
                runtimes._ve_settings(ctx, patch, force=True)
            self.assertEqual(refused.exception.status, status, patch)
        self.assertEqual(self.on_disk(root), before, "nothing that package does not take is ever written")
        # Whatever the goal and the output, a plan names only values its script lists.
        for pc in ("rtx3060", "rtx4060", "radeon", "integrated", "unknown"):
            other, _root = self.make(self.source, pc=pc)
            for goal in ("quality", "balance", "smooth"):
                for target in ("1080p", "1440p", "4k"):
                    values = tuning.set_wish(other, {"goal": goal, "target": target})["plan"]["values"]
                    for key, value in values.items():
                        self.assertIn(value, found["choices"][key], (pc, goal, target, key))

    @unittest.skipUnless(fixtures.can_start(), "Windows PowerShell and Python's venv launcher are needed")
    def test_play_apply_and_the_safe_start_all_start_it(self):
        ctx, root = self.make(self.source, runnable=True)       # its own settings file: clear, 1920x1080, cap 60
        self.assertEqual(len(self.on_disk(root)), 22)
        # 1. PLAY, as the package comes.
        plan = runtimes.launch_plan(ctx)
        self.assertNotIn("-SafeMode", plan["argv"])
        self.assertNotIn("-Set", plan["argv"], "its own settings need nothing handed over")
        first = self.started(plan, root)
        self.assertEqual((first["env"]["COGNAC_RESOLUTION"], first["env"]["COGNAC_UPSCALER_SCALE"], first["env"]["COGNAC_FRAME_RATE"]),
                         ("1920x1080", "0.667", "60"))
        self.assertEqual({k: first["env"].get(k) for k in plan["expected"]["env"]}, plan["expected"]["env"],
                         "what the launch check says the runtime gets is what it got")
        self.assertIn(b"label    cognac-play", first["session"]["run.txt"])
        # 2. «Применить» of the tuning page: the owner's 2K mode, and the file is still that package's 22 keys.
        tuning.set_wish(ctx, {"goal": "quality", "target": "1440p"})
        tuning.apply(ctx, {"confirm": True}, force=True)
        disk = self.on_disk(root)
        self.assertEqual(len(disk), 22)
        listed = features.script_allowed(self.script)
        self.assertEqual({key: value for key, value in disk.items() if value not in listed[key]}, {})
        plan = runtimes.launch_plan(ctx)
        self.assertEqual(plan["set"], ["COGNAC_CITY_DETAIL="], "that script forces the City Detail filter for Metro: taken away")
        second = self.started(plan, root)
        self.assertEqual({key: second["env"].get(key) for key in REFERENCE}, REFERENCE)
        self.assertNotIn("COGNAC_CITY_DETAIL", second["env"], "the sharpness chosen is the one that works")
        self.assertEqual(second["argv"][1:], ["--execute", "--console", "series-s", "--", "-skipToIIS"])
        self.assertTrue(second["options"].startswith("; Cognac Metro."))
        check = tuning.launch_check(ctx)
        self.assertEqual((check["problems"], check["output"], check["render"]), ([], "2560x1440", "1712x960"))
        self.assertIn("своя версия скрипта запуска", " ".join(check["notes"]))
        # 3. The switches every Cognac runtime has reach it through -Set (the script itself knows none of them).
        runtimes._ve_settings(ctx, {"texture_detail": "1", "detail": "1", "native_math": "0", "fg": "2x"}, force=True)
        plan = runtimes.launch_plan(ctx)
        third = self.started(plan, root)
        self.assertEqual((third["env"]["COGNAC_TEXTURE_DETAIL"], third["env"]["COGNAC_CITY_DETAIL"],
                          third["env"]["COGNAC_CITY_NATIVE_MATH"], third["env"]["COGNAC_FRAME_GENERATION"],
                          third["env"]["COGNAC_FRAME_GENERATOR"]), ("1", "1", "0", "2x", "fsr"))
        # 4. The safe start: that script has no -SafeMode, so the launcher takes the variables away itself.
        before = self.on_disk(root)
        plan = runtimes.launch_plan(ctx, safe=True)
        self.assertNotIn("-SafeMode", plan["argv"])
        safe = self.started(plan, root)
        self.assertEqual(safe["env"]["COGNAC_SAFE_MODE"], "1")
        self.assertEqual({name: safe["env"].get(name, "") for name in features.EXPERIMENTAL_ENV}, features.SAFE_VALUES)
        self.assertEqual(safe["env"]["COGNAC_RESOLUTION"], "2560x1440")
        self.assertIn(b"label    cognac-safe", safe["session"]["run.txt"])
        self.assertEqual(self.on_disk(root), before, "a safe start writes nothing")

    @unittest.skipUnless(fixtures.can_start(), "Windows PowerShell and Python's venv launcher are needed")
    def test_why_a_newer_value_is_never_given_to_it(self):
        # What that script does with a value of a newer package, and with one it lists: the reason the launcher
        # keeps to its list.
        refused = fixtures.fake_package(os.path.join(self.tmp, "newer value"), source=self.source, runnable=True,
                                        settings=dict(self.on_disk(self.source), sharp="1"))
        found = fixtures.run_start(fixtures.script_command(refused, self.game), refused, self.game)
        self.assertEqual((found["code"], found["started"]), (1, False))
        self.assertIn("Invalid Cognac setting: sharp", found["err"] + found["out"])
        ctx, root = self.make(self.source, settings=dict(self.on_disk(self.source), sharp="1"))
        problems = runtimes.preflight(ctx)
        self.assertIn("sharp=1", problems[0]["text"])
        self.assertIn("не принимает", problems[0]["text"])
        with self.assertRaises(common.ApiError):
            runtimes.launch_plan(ctx)


@unittest.skipUnless(os.path.isfile(os.path.join(NEXT, "bin", "launch.ps1")), "runtime-next\\package is not in this tree")
class CognacNext(Case):
    def test_listed_as_itself_with_its_own_switches(self):
        ctx, root = self.make(NEXT, pc="rtx4060", brand=False)    # its executable carries no "Cognac build" mark
        view = runtimes.listing(ctx)["runtimes"][0]
        self.assertTrue(view["kind"].startswith("Cognac Next"))
        self.assertEqual((view["experimental"], view["status"], view["active"]), (True, "supported", True))
        self.assertEqual((view["own_data"], view["own_cache"]), (os.path.join(root, "data"), os.path.join(root, "cache")))
        found = runtimes._ve_settings(ctx)
        self.assertEqual((found["features_file"]["experimental"], found["file"]["state"], found["file"]["refused"]), (True, "ok", []))
        rows = {row["key"]: row for row in found["optional"]}
        for key in ("reflex", "fg", "frame_warp", "async_compute", "weather_fix", "texture_detail", "detail"):
            self.assertTrue(rows[key]["available"], key)
        self.assertIn("nvngx_latewarp.dll", rows["frame_warp"]["note"], "its library is not in the package: said")
        for key in ("shadow_blocks_fix", "upscaler_sharpener", "layer_mips_off_thread", "fast_shaders", "weather", "time"):
            self.assertFalse(rows[key]["available"], key)
        self.assertEqual([v["value"] for v in rows["fg"]["values"] if not v["reason"]], ["off", "2x"],
                         "it has no MVFG: above 2x is DLSS's, chosen as the generator first")
        # What its own script lists, and nothing else: no Metro+, no sharpness 0.8 or 1 until that script has them.
        script = runtimes._ve_script(root)
        listed = features.script_allowed(script)
        self.assertEqual(found["choices"]["sharp"], [v for v in runtimes._VE_ALLOWED["sharp"] if v in listed["sharp"]])
        self.assertEqual(found["choices"]["profile"], [v for v in runtimes._VE_ALLOWED["profile"] if v in listed["profile"]
                                                       and (v != "metro-plus" or os.path.isfile(os.path.join(root, "tools", "presets", "settings-metro-plus.ini")))])
        # The keys of its own that this launcher has no switch for stay in its file through a save.
        before = self.on_disk(root)
        own = {key: before[key] for key in before if key not in runtimes._VE_ALLOWED}
        runtimes._ve_settings(ctx, {"cap": "60"}, force=True)
        after = self.on_disk(root)
        self.assertEqual({key: after.get(key) for key in own}, own)
        self.assertEqual(after["cap"], "60")

    @unittest.skipUnless(fixtures.can_start(), "Windows PowerShell and Python's venv launcher are needed")
    def test_play_and_the_safe_start_through_its_own_script(self):
        ctx, root = self.make(NEXT, pc="rtx4060", brand=False, runnable=True)
        runtimes._ve_settings(ctx, {"async_compute": "1", "reflex": "on"}, force=True)
        plan = runtimes.launch_plan(ctx)
        self.assertEqual(plan["describe"]["experimental"], ["async_compute"])
        found = self.started(plan, root)
        env = found["env"]
        self.assertEqual({key: env.get(key) for key in REFERENCE}, dict(REFERENCE, COGNAC_SHARPENING="1"),
                         "its settings file is the owner's 2K mode, with RCAS at 1 for NIS at 0.4")
        self.assertEqual((env["COGNAC_ASYNC_COMPUTE"], env["COGNAC_REFLEX"]), ("1", "on"))
        self.assertTrue(features.script_safe(runtimes._ve_script(root)))
        safe = runtimes.launch_plan(ctx, safe=True)
        self.assertIn("-SafeMode", safe["argv"])
        quiet = self.started(safe, root)
        self.assertEqual(quiet["env"]["COGNAC_SAFE_MODE"], "1")
        self.assertNotIn("COGNAC_ASYNC_COMPUTE", quiet["env"])
        self.assertEqual(quiet["env"]["COGNAC_MFG_UNLOCKER"], "0", "its own table does not count it: the launcher says it")
        self.assertEqual(quiet["env"]["COGNAC_REFLEX"], "on")
        check = tuning.launch_check(ctx)
        self.assertEqual(check["problems"], [])
        self.assertIn("своя версия скрипта запуска", " ".join(check["notes"]))


if __name__ == "__main__":
    unittest.main()
