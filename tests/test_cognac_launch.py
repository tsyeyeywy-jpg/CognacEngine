#!/usr/bin/env python3
"""What a start really gives the runtime: the shipped runtime-src/package/bin/launch.ps1, run for real.

    python -I tests/test_cognac_launch.py

THE GAME IS NEVER STARTED, and no runtime executable is. Each test makes a runtime package of its own in a temp
folder (launcher/cognac/tools/fixtures.py fake_package): a copy of the shipped launch script and option files, and in
place of bin\\Cognac.exe a copy of Python's own venv launcher, which runs a few lines that write down the arguments
and the environment they were started with. So the script is the real one and what it hands over is read back, not
predicted. Skipped where Windows PowerShell or that launcher is not there.

Covered: an existing settings file (the owner's, of before every optional key) starts exactly as before, except that
the City Detail filter is no longer forced; the table of backend/features.py and the script agree on every variable
and every appended option line (so the launch check of the "Подбор настроек" page tells the truth); values are
checked strictly; nothing a runtime does not declare is passed; a component that is not installed is not asked for
and the start goes on; a safe start, the script's own (-SafeMode) and the launcher's (-Set), sets COGNAC_SAFE_MODE=1,
leaves the experimental features out and writes nothing; the settings file wins over user.env in a profile start; the
session folder keeps the options file and the settings file; and the launcher's own start (runtimes.launch_plan):
what the page saved is what the stand-in received.
"""
from __future__ import annotations

import concurrent.futures
import hashlib
import importlib.util
import json
import os
import shutil
import sys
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
features = runtimes.features
fixtures = load("cognac_fixtures", os.path.join(COGNAC, "tools", "fixtures.py"))
core = common.load_core()
common.set_language("en")

# The owner's settings file of 2026-12-15 (D:\CognacEngine-3060\cognac-settings.json), copied as text: a file of
# before every optional key. It must start as it always did.
OWNER_FILE = """{
  "profile": "metro",
  "console": "series-s",
  "output": "2560x1440",
  "scale": "0.667",
  "mode": "borderless",
  "hdr": "0",
  "vsync": "0",
  "tearing": "1",
  "cap": "120",
  "pacing": "0",
  "upscaler": "dlss",
  "preset": "K",
  "sharp": "0.4",
  "fg": "off",
  "af": "16x",
  "controls": "mnk",
  "prompts": "auto",
  "triggers": "1",
  "mods": "1",
  "intro": "0",
  "mips": "2560",
  "warm": "1"
}
"""
OWNER = json.loads(OWNER_FILE)
# What the script of before 2026-12-15 gave the runtime for that file (read back the same way, with the stand-in,
# on 2026-12-15, before the script was changed): every variable, and the arguments.
BEFORE = {
    "COGNAC_ANISOTROPY": "16x", "COGNAC_CACHE_DIR": "<root>\\cache", "COGNAC_CITY_DETAIL": "1",
    "COGNAC_CITY_FPS": "ab", "COGNAC_CITY_NATIVE_MATH": "1", "COGNAC_CONTROLS": "mnk",
    "COGNAC_DATA_DIR": "<root>\\data", "COGNAC_DISPLAY_MODE": "borderless", "COGNAC_DLSS_PATH": "<root>\\bin\\dlss",
    "COGNAC_DLSS_PRESET": "K", "COGNAC_DS_TRIGGERS": "1", "COGNAC_FRAME_GENERATION": "off",
    "COGNAC_FRAME_RATE": "120", "COGNAC_FRAME_TIMES": "<root>\\logs\\frames.csv",
    "COGNAC_FSR_PATH": "<root>\\bin\\fsr", "COGNAC_KEEP_DRAWN_PIPELINES": "1", "COGNAC_KEEP_DRAWN_SIBLINGS": "1",
    "COGNAC_KEEP_WORLD_LOAD": "1", "COGNAC_KEPT_MIPS_MB": "2560", "COGNAC_MFG_UNLOCKER": "0",
    "COGNAC_PIPELINE_CACHE_DIR": "<root>\\cache\\pipelines", "COGNAC_PROMPTS": "auto",
    "COGNAC_RESOLUTION": "2560x1440", "COGNAC_SHARPENING": "0.4", "COGNAC_TEXTURE_DETAIL": "0",
    "COGNAC_UPSCALER": "dlss", "COGNAC_UPSCALER_SCALE": "0.667", "COGNAC_WARM_MANIFEST": "1", "RUST_LOG": "info",
}
BEFORE_ARGV = ["<game>\\game_scarlett_master.exe", "--execute", "--console", "series-s", "--", "-skipToIIS"]
EVERY = sorted(features.FEATURES)
SHIPPED = features.read_features(fixtures.PACKAGE)["features"]
# A runtime from before the rows of 1.5: what it declares of them is nothing.
EARLIER = ["fg-2x", "fg-3x", "fg-4x", "fg-5x", "fg-6x", "fg-dlss", "fg-mvfg", "mfg-unlocker", "reflex", "weather-fix"]
# Every variable a setting decides: what the script must agree with the table on.
DECIDED = sorted(set(features.BASE_ENV.values()) | {row["env"] for row in features.OPTIONAL if row["env"]}
                 | {name for row in features.OPTIONAL for name, _value in row["soft"]}
                 | {features.SAFE_ENV, "COGNAC_MFG_UNLOCKER"})
ALL_ON = dict(OWNER, detail="1", texture_detail="1", upscaler_sharpener="rcas", dlss_reactive_mask="on",
              anisotropy_all="on", texture_pace="on", native_math="0", shadow_blocks_fix="1", fast_shaders="1",
              reflex="on", fg="4x", fg_gen="mvfg", mfg_unlocker="1", pipeline_prewarm="1024", frame_warp="1",
              frame_warp_deg="2.5", neural="1", async_compute="1", layer_mips_off_thread="on", weather_fix="1",
              game_clock="on", weather="rain", time="night")
LIBRARIES = ("mfg\\MFGUnlocker.dll", "dlss-nr-compat\\nvngx_dlssnr.dll")


@unittest.skipUnless(fixtures.can_start(), "Windows PowerShell and Python's venv launcher are needed")
class Case(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac launch Тест ")
        self.game = fixtures.fake_game(os.path.join(self.tmp, "Игра"))
        self.count = 0

    def tearDown(self):
        for _ in range(40):
            shutil.rmtree(self.tmp, ignore_errors=True)
            if not os.path.exists(self.tmp):
                break
            time.sleep(0.05)

    def package(self, settings=OWNER_FILE, declared=None, **kw) -> str:
        self.count += 1
        return fixtures.fake_package(os.path.join(self.tmp, f"Cognac {self.count}"), features=declared,
                                     settings=settings, runnable=True, **kw)

    def start(self, root: str, *extra: str) -> dict:
        return fixtures.run_start(fixtures.script_command(root, self.game, *extra), root, self.game)

    def many(self, cases: dict) -> dict:
        """{name: (root, extra arguments)} started four at a time; {name: what the stand-in was given}."""
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            jobs = {name: pool.submit(self.start, root, *extra) for name, (root, extra) in cases.items()}
            return {name: job.result() for name, job in jobs.items()}


class AnExistingSettingsFile(Case):
    def test_the_owner_s_file_starts_as_before_without_the_city_detail_filter(self):
        expected = {name: value for name, value in BEFORE.items() if name != "COGNAC_CITY_DETAIL"}
        cases = {"no feature file": (self.package(), ()), "the shipped feature file": (self.package(declared=SHIPPED), ()),
                 "every feature declared": (self.package(declared=EVERY), ())}
        for name, found in self.many(cases).items():
            with self.subTest(package=name):
                self.assertEqual((found["code"], found["started"]), (0, True), found["err"] or found["out"])
                self.assertEqual(found["env"], expected)
                self.assertEqual(found["argv"], BEFORE_ARGV)
                self.assertEqual(found["appended"], [], "nothing is added to the profile's options file")
                self.assertTrue(found["options"].startswith("; Cognac Metro."))
                for variable in features.EXPERIMENTAL_ENV + (features.SAFE_ENV, "COGNAC_CITY_DETAIL"):
                    self.assertEqual(found["env"].get(variable), "0" if variable == "COGNAC_MFG_UNLOCKER" else None, variable)
        for root, _extra in cases.values():
            with open(os.path.join(root, "cognac-settings.json"), encoding="utf-8") as f:
                self.assertEqual(f.read(), OWNER_FILE, "a start writes nothing into the settings file")

    def test_a_file_with_a_byte_order_mark_and_one_with_a_former_key_missing(self):
        bom = self.package(settings=b"\xef\xbb\xbf" + OWNER_FILE.encode("utf-8"))
        short = self.package(settings={k: v for k, v in OWNER.items() if k != "scale"})
        found = self.many({"bom": (bom, ()), "short": (short, ())})
        self.assertEqual((found["bom"]["code"], found["bom"]["env"]["COGNAC_RESOLUTION"]), (0, "2560x1440"))
        self.assertEqual(runtimes._ve_read(bom)["output"], "2560x1440", "the launcher reads the same file the same way")
        self.assertEqual((found["short"]["code"], found["short"]["started"]), (1, False))
        self.assertIn("Invalid Cognac setting: scale", found["short"]["err"] + found["short"]["out"])


class TheTableAndTheScriptAgree(Case):
    def check(self, name: str, root: str, found: dict, declared, safe: bool = False) -> None:
        with open(os.path.join(root, "cognac-settings.json"), encoding="utf-8-sig") as f:
            settings = json.load(f)
        expected = features.predict(settings, declared, safe, root)
        with self.subTest(case=name):
            self.assertEqual((found["code"], found["started"]), (0, True), found["err"] or found["out"])
            self.assertEqual({key: found["env"].get(key) for key in DECIDED},
                             {key: expected["env"].get(key) for key in DECIDED})
            lines, section = [], None
            for line in found["appended"]:
                if line.startswith("["):
                    section = line.strip("[]")
                else:
                    lines.append((section, line))
            self.assertEqual(lines, expected["options"])
            with open(os.path.join(root, "tools", "presets", expected["preset"]), encoding="ascii") as f:
                self.assertTrue(found["options"].startswith(f.read().rstrip("\n")), "the profile's own options file")
            self.assertEqual(found["argv"][1:], ["--execute"] + expected["arguments"])

    def test_every_variable_and_every_option_line(self):
        plus = dict(OWNER, profile="metro-plus")
        held = dict(plus, upscaler_sharpener="nis", dlss_reactive_mask="off", anisotropy_all="off", texture_pace="off",
                    pipeline_prewarm="off", game_clock="off", fast_shaders="0")
        cases = {
            "everything on, declared, libraries there": (ALL_ON, EVERY, {"files": LIBRARIES}, ()),
            "everything on, nothing declared": (ALL_ON, None, {}, ()),
            "everything on, the shipped features": (ALL_ON, SHIPPED, {"files": LIBRARIES}, ()),
            "everything on, an earlier runtime": (ALL_ON, EARLIER, {"files": LIBRARIES}, ()),
            "everything on, declared, no library": (ALL_ON, EVERY, {}, ()),
            "frame warp with fsr generation": (dict(OWNER, frame_warp="1", fg="2x"), EVERY, {}, ()),
            "frame warp with dlss generation": (dict(OWNER, frame_warp="1", fg="2x", fg_gen="dlss"), EVERY, {}, ()),
            "six times, generator by itself": (dict(OWNER, fg="6x"), EVERY, {}, ()),
            "four times with fsr": (dict(OWNER, fg="4x", fg_gen="fsr"), EVERY, {}, ()),
            "five times, mvfg not declared": (dict(OWNER, fg="5x"), ["fg-5x"], {}, ()),
            "metro plus, its name only": (plus, EVERY, {}, ()),
            "metro plus, its name only, shipped": (plus, SHIPPED, {}, ()),
            "metro plus, its name only, an earlier runtime": (plus, EARLIER, {}, ()),
            "metro plus, every row switched off": (held, EVERY, {}, ()),
            "async compute": (dict(OWNER, async_compute="1"), EVERY, {}, ()),
            "async compute, own thread count": (dict(OWNER, async_compute="1"), EVERY,
                                               {"user_env": "COGNAC_SUBRENDER_WORKERS=8\n"}, ()),
            "series x, intro, vsync, hdr, no mods": (dict(OWNER, console="series-x", intro="1", vsync="1", hdr="1",
                                                         mods="0", pacing="1", controls="auto", upscaler="fsr",
                                                         profile="quality"), EVERY, {}, ()),
        }
        roots = {name: self.package(settings=settings, declared=declared, **kw)
                 for name, (settings, declared, kw, _extra) in cases.items()}
        found = self.many({name: (roots[name], cases[name][3]) for name in cases})
        for name, (_settings, declared, _kw, _extra) in cases.items():
            self.check(name, roots[name], found[name], declared or ())
        on = found["everything on, declared, libraries there"]
        self.assertEqual(on["env"]["COGNAC_FRAME_GENERATOR"], "mvfg")
        self.assertEqual(on["env"]["COGNAC_FRAME_WARP"], "1", "with MVFG only because this runtime declares the pairing")
        earlier = found["everything on, an earlier runtime"]
        self.assertNotIn("COGNAC_FRAME_WARP", earlier["env"])
        self.assertEqual((on["env"]["COGNAC_NEURAL_RENDERING"], on["env"]["COGNAC_MFG_UNLOCKER"]), ("1", "1"))
        self.assertIn("async_compute_enabled = on", on["appended"])
        self.assertIn("layer_mips_off_thread = on", on["appended"], "the layer's own key of the streaming row")
        self.assertNotIn("layer_mips_off_thread = on", earlier["options"])
        self.assertLess(on["options"].index("async_compute_enabled = off"), on["options"].index("async_compute_enabled = on"),
                        "the appended line is the last one: it wins over the profile's")
        bare = found["everything on, nothing declared"]
        self.assertEqual({key: bare["env"][key] for key in bare["env"] if key in features.EXPERIMENTAL_ENV},
                         {"COGNAC_MFG_UNLOCKER": "0"}, "every start says the unlocker's word")
        self.assertEqual(bare["env"]["COGNAC_FRAME_GENERATION"], "off")
        self.assertIn("shadow_soft_shadows = low", bare["appended"], "an existing option of the title needs no feature")
        no_library = found["everything on, declared, no library"]
        self.assertNotIn("COGNAC_NEURAL_RENDERING", no_library["env"], "the game starts without the missing library")
        self.assertEqual(no_library["env"]["COGNAC_MFG_UNLOCKER"], "0")
        self.assertEqual(found["frame warp with dlss generation"]["env"]["COGNAC_FRAME_WARP"], "1")
        self.assertNotIn("COGNAC_FRAME_WARP", found["frame warp with fsr generation"]["env"])
        self.assertEqual(found["metro plus, its name only"]["env"].get("COGNAC_FAST_SHADERS"), "1")
        self.assertNotIn("COGNAC_FAST_SHADERS", found["metro plus, its name only, an earlier runtime"]["env"])
        self.assertIn("upscaler_sharpener = rcas", found["metro plus, its name only"]["options"])
        self.assertEqual(found["metro plus, every row switched off"]["appended"][:2], ["[picture]", "upscaler_sharpener = nis"])
        self.assertEqual(found["async compute, own thread count"]["env"]["COGNAC_SUBRENDER_WORKERS"], "8")
        self.assertIn("6 or more threads", found["async compute, own thread count"]["out"])

    def test_a_safe_start_by_the_script_and_by_the_launcher(self):
        words = features.set_words(ALL_ON, EVERY, None, safe=True)[0]
        self.assertEqual(words[0], "COGNAC_SAFE_MODE=1")
        launcher_words = ",".join(words[:1 + len(features.EXPERIMENTAL_ENV)])
        cases = {"the script's own": (self.package(settings=ALL_ON, declared=EVERY, files=LIBRARIES), ("-SafeMode",)),
                 "the launcher's": (self.package(settings=ALL_ON, declared=EVERY, files=LIBRARIES), ("-Set", launcher_words)),
                 "against the player's own switch": (self.package(settings=ALL_ON, declared=EVERY, files=LIBRARIES,
                                                                  user_env="COGNAC_FRAME_WARP=1\nCOGNAC_NEURAL_RENDERING=1\n"),
                                                     ("-SafeMode", "-Set", "COGNAC_FRAME_WARP=1"))}
        before = {name: self.state(root) for name, (root, _extra) in cases.items()}
        for name, found in self.many(cases).items():
            with self.subTest(case=name):
                self.assertEqual((found["code"], found["started"]), (0, True), found["err"] or found["out"])
                self.assertEqual(found["env"].get("COGNAC_SAFE_MODE"), "1")
                self.assertEqual({variable: found["env"].get(variable, "") for variable in features.EXPERIMENTAL_ENV},
                                 features.SAFE_VALUES, "nothing of them, and the unlocker told 0")
                for option in ("dlss_reactive_mask", "anisotropy_all", "texture_pace", "pipeline_prewarm", "layer_mips_off_thread"):
                    if name != "the launcher's":        # the variables alone cannot keep a line of the file out
                        self.assertNotIn(option, " ".join(found["appended"]))
                self.assertEqual((found["env"]["COGNAC_REFLEX"], found["env"]["COGNAC_FRAME_GENERATION"]), ("on", "4x"),
                                 "everything that is not experimental is as chosen")
                self.assertEqual(self.state(cases[name][0]), before[name], "the settings, the caches and the saves are as they were")
        self.check("the script's own", cases["the script's own"][0], self.many({"x": cases["the script's own"]})["x"], EVERY, safe=True)

    def test_a_safe_start_takes_metro_for_metro_plus(self):
        extras = features.PROFILE_EXTRAS["metro-plus"]
        files = {"its name only": dict(OWNER, profile="metro-plus"),
                 "its name, sharpness 1": dict(OWNER, profile="metro-plus", sharp="1"),
                 "its name, sharpness 0.8": dict(OWNER, profile="metro-plus", sharp="0.8"),
                 "as the launcher saves it": dict(OWNER, profile="metro-plus", sharp="1", **extras),
                 "metro, the player's own sharpness": dict(OWNER, sharp="1")}
        roots = {name: self.package(settings=settings, declared=EVERY) for name, settings in files.items()}
        found = self.many({name: (root, ("-SafeMode",)) for name, root in roots.items()})
        for name, root in roots.items():
            self.check(name, root, found[name], EVERY, safe=True)
            self.assertTrue(found[name]["options"].startswith("; Cognac Metro."), name)
            for option in ("dlss_reactive_mask", "anisotropy_all", "texture_pace", "pipeline_prewarm"):
                self.assertNotIn(option, found[name]["options"], name)
        self.assertEqual({name: one["env"]["COGNAC_SHARPENING"] for name, one in found.items()},
                         {"its name only": "0.4", "its name, sharpness 1": "0.4", "its name, sharpness 0.8": "0.3",
                          "as the launcher saves it": "1", "metro, the player's own sharpness": "1"})
        self.assertEqual(found["as the launcher saves it"]["appended"], ["[picture]", "upscaler_sharpener = rcas"])

    def state(self, root: str) -> dict:
        """The settings file, and a save and a cache file put there, by their SHA-256."""
        for rel in (("cache", "pipelines", "blob.bin"), ("data", "7952987A", "storage", "save.bin")):
            path = os.path.join(root, *rel)
            if not os.path.isfile(path):
                os.makedirs(os.path.dirname(path), exist_ok=True)
                with open(path, "wb") as f:
                    f.write(b"kept " + "/".join(rel).encode())
        out = {}
        for rel in (("cognac-settings.json",), ("cache", "pipelines", "blob.bin"), ("data", "7952987A", "storage", "save.bin")):
            with open(os.path.join(root, *rel), "rb") as f:
                out[rel[-1]] = hashlib.sha256(f.read()).hexdigest()
        return out


class StrictValuesAndThePlayersOwnFiles(Case):
    def test_a_value_out_of_its_list_stops_the_start(self):
        bad = {"frame_warp_deg": "4.5", "frame_warp": "yes", "pipeline_prewarm": "4096", "fg": "7x", "reflex": "max",
               "async_compute": 1, "native_math": "2", "upscaler_sharpener": "cas", "layer_mips_off_thread": "1",
               "sharp": "0.7"}
        roots = {key: self.package(settings=dict(OWNER, **{key: value}), declared=EVERY) for key, value in bad.items()}
        roots["frame_warp_deg low"] = self.package(settings=dict(OWNER, frame_warp_deg="0.9"), declared=EVERY)
        good = {"sharp 0.8": self.package(settings=dict(OWNER, sharp="0.8")), "sharp 1": self.package(settings=dict(OWNER, sharp="1"))}
        found_all = self.many({key: (root, ()) for key, root in {**roots, **good}.items()})
        for key in roots:
            found = found_all[key]
            with self.subTest(key=key):
                self.assertEqual((found["code"], found["started"]), (1, False))
                self.assertIn("Invalid Cognac setting: " + key.split()[0], found["err"] + found["out"])
        # The two values RCAS's scale needs (RCAS 1 is about NIS 0.4) are values of `sharp` now.
        self.assertEqual({key: (found_all[key]["code"], found_all[key]["env"].get("COGNAC_SHARPENING")) for key in good},
                         {"sharp 0.8": (0, "0.8"), "sharp 1": (0, "1")})

    def test_the_settings_file_wins_over_user_env_and_the_player_s_set_wins_over_both(self):
        # The owner's user.env still says 1920x1080 x 0.5 (profile-1080p.cmd, 13 December): a start in profile mode,
        # which is the launcher's only one, must not take it.
        own = "COGNAC_RESOLUTION=1920x1080\nCOGNAC_UPSCALER_SCALE=0.5\nCOGNAC_KEPT_MIPS_MB=2048\nCOGNAC_MINE=kept\n"
        cases = {"profile": (self.package(user_env=own), ()),
                 "set": (self.package(user_env=own), ("-Set", "COGNAC_CITY_DETAIL=1,COGNAC_RESOLUTION=3840x2160"))}
        found = self.many(cases)
        env = found["profile"]["env"]
        self.assertEqual((env["COGNAC_RESOLUTION"], env["COGNAC_UPSCALER_SCALE"], env["COGNAC_KEPT_MIPS_MB"], env["COGNAC_MINE"]),
                         ("2560x1440", "0.667", "2560", "kept"))
        self.assertEqual((found["set"]["env"]["COGNAC_CITY_DETAIL"], found["set"]["env"]["COGNAC_RESOLUTION"]),
                         ("1", "3840x2160"), "a switch the player gives by hand for one start still wins")

    def test_another_profile_for_one_start_leaves_the_settings_file_alone(self):
        root, wrong = self.package(declared=SHIPPED), self.package(declared=SHIPPED)
        found = self.many({"once": (root, ("-ProfileOnce", "metro-plus")), "wrong": (wrong, ("-ProfileOnce", "ultra"))})
        once = found["once"]
        self.assertEqual((once["code"], once["started"]), (0, True), once["err"] or once["out"])
        with open(os.path.join(root, "tools", "presets", "settings-metro-plus.ini"), encoding="ascii") as f:
            self.assertTrue(once["options"].startswith(f.read().rstrip("\n")), "the other profile's options file")
        for name in ("COGNAC_RESOLUTION", "COGNAC_UPSCALER_SCALE", "COGNAC_DLSS_PRESET", "COGNAC_ANISOTROPY"):
            self.assertEqual(once["env"][name], BEFORE[name], "the 2K mode of the settings file stays")
        self.assertEqual(once["env"]["COGNAC_SHARPENING"], "1", "0.4 was chosen for NIS; Metro+ sharpens with RCAS")
        self.assertIn(b"profile  metro-plus", once["session"]["run.txt"])
        with open(os.path.join(root, "cognac-settings.json"), encoding="utf-8") as f:
            self.assertEqual(f.read(), OWNER_FILE)
        self.assertEqual((found["wrong"]["code"], found["wrong"]["started"]), (1, False))
        self.assertIn("Invalid Cognac setting: profile", found["wrong"]["err"] + found["wrong"]["out"])

    def test_the_sharpness_and_the_rows_go_with_the_profile_of_one_start(self):
        saved = dict(OWNER, profile="metro-plus", sharp="1", **features.PROFILE_EXTRAS["metro-plus"])
        own = dict(saved, pipeline_prewarm="2048", sharp="0.6")
        plus, metro = ("-ProfileOnce", "metro-plus"), ("-ProfileOnce", "metro")
        cases = {"no RCAS in this runtime": (self.package(declared=EARLIER), plus),
                 "NIS chosen by hand": (self.package(settings=dict(OWNER, upscaler_sharpener="nis"), declared=SHIPPED), plus),
                 "another sharpness": (self.package(settings=dict(OWNER, sharp="0.3"), declared=SHIPPED), plus),
                 "already Metro+": (self.package(settings=dict(saved, sharp="0.4"), declared=SHIPPED), plus),
                 "Metro for Metro+": (self.package(settings=saved, declared=EVERY), metro),
                 "Metro for Metro+, own values": (self.package(settings=own, declared=EVERY), metro),
                 "given by hand": (self.package(declared=SHIPPED), plus + ("-Set", "COGNAC_SHARPENING=0.5"))}
        found = self.many(cases)
        for name, one in found.items():
            self.assertEqual((one["code"], one["started"]), (0, True), name + ": " + (one["err"] or one["out"]))
        self.assertEqual({name: one["env"]["COGNAC_SHARPENING"] for name, one in found.items()},
                         {"no RCAS in this runtime": "0.4", "NIS chosen by hand": "0.4", "another sharpness": "0.3",
                          "already Metro+": "0.4", "Metro for Metro+": "0.4", "Metro for Metro+, own values": "0.6",
                          "given by hand": "0.5"})
        # Metro in the place of Metro+ for one start is Metro: the rows the launcher wrote with Metro+ are left out.
        one = found["Metro for Metro+"]
        self.assertEqual((one["appended"], one["options"].startswith("; Cognac Metro.")), ([], True))
        self.assertNotIn("COGNAC_FAST_SHADERS", one["env"])
        self.assertEqual(found["Metro for Metro+, own values"]["appended"], ["[picture]", "pipeline_prewarm = 2048"],
                         "a value of the player's own is no row of Metro+")

    def test_the_session_folder_keeps_the_options_and_the_settings_it_ran_with(self):
        root = self.package(settings=dict(OWNER, shadow_blocks_fix="1"))
        found = self.start(root)
        self.assertEqual(found["code"], 0, found["err"])
        self.assertEqual(sorted(found["session"]), ["cognac-settings.json", "options.ini", "play.log", "run.txt"])
        self.assertEqual(found["session"]["options.ini"].decode("ascii").replace("\r\n", "\n"),
                         found["options"].replace("\r\n", "\n"))
        self.assertIn(b"shadow_soft_shadows = low", found["session"]["options.ini"])
        with open(os.path.join(root, "cognac-settings.json"), "rb") as f:
            self.assertEqual(found["session"]["cognac-settings.json"], f.read())


class ThroughTheLauncher(Case):
    """runtimes.launch_plan: the command the Play button runs, started as it is, against the stand-in."""

    def ctx_for(self, root: str):
        ctx = common.Context(repo=os.path.join(self.tmp, "app"), settings_dir=os.path.join(self.tmp, f"settings {self.count}"),
                             can_run=False, core=core)
        os.makedirs(ctx.repo, exist_ok=True)
        ctx.update_settings(game_dir=self.game)
        records = runtimes.identify(root)
        self.assertEqual(records[0]["status"], "supported", records[0].get("problems"))
        runtimes.remember(ctx, records, "test", activate=True)
        return ctx

    def test_what_the_page_saved_is_what_the_runtime_is_given(self):
        root = self.package(settings=None, declared=EVERY, files=LIBRARIES + ("dlss\\nvngx_dlss.dll",))
        ctx = self.ctx_for(root)
        with self.assertRaises(common.ApiError) as refused:
            runtimes._ve_settings(ctx, {"output": "2560x1440"})
        self.assertEqual(refused.exception.status, 409, "a page cannot change the package in preview")
        wanted = {"profile": "metro", "console": "series-s", "output": "2560x1440", "scale": "0.667", "upscaler": "dlss",
                  "preset": "K", "sharp": "0.4", "af": "16x", "fg": "off", "cap": "40", "reflex": "on", "texture_detail": "1",
                  "native_math": "0", "shadow_blocks_fix": "1", "upscaler_sharpener": "rcas"}
        page = runtimes._ve_settings(ctx, wanted, force=True)["values"]
        with open(os.path.join(root, "cognac-settings.json"), encoding="utf-8") as f:
            on_disk = json.load(f)
        for key, value in wanted.items():
            self.assertEqual((page[key], on_disk[key]), (value, value), key)
        plan = runtimes.launch_plan(ctx)
        self.assertEqual(plan["argv"][plan["argv"].index("-CognacMode") + 1], "clear", "always the profile mode")
        self.assertNotIn("-Set", plan["argv"], "the shipped script reads the file itself")
        found = fixtures.run_start(plan["argv"], root, self.game)
        self.assertEqual((found["code"], found["started"]), (0, True), found["err"] or found["out"])
        env = found["env"]
        self.assertEqual({key: env.get(key) for key in DECIDED}, {key: plan["expected"]["env"].get(key) for key in DECIDED})
        self.assertEqual((env["COGNAC_RESOLUTION"], env["COGNAC_UPSCALER_SCALE"], env["COGNAC_DLSS_PRESET"],
                          env["COGNAC_SHARPENING"], env["COGNAC_ANISOTROPY"], env["COGNAC_FRAME_GENERATION"],
                          env["COGNAC_FRAME_RATE"], env["COGNAC_REFLEX"], env["COGNAC_TEXTURE_DETAIL"],
                          env["COGNAC_CITY_NATIVE_MATH"]),
                         ("2560x1440", "0.667", "K", "0.4", "16x", "off", "40", "on", "1", "0"))
        self.assertEqual(found["argv"][1:], ["--execute", "--console", "series-s", "--", "-skipToIIS"])
        self.assertTrue(found["options"].startswith("; Cognac Metro."))
        self.assertIn("upscaler_sharpener = rcas", found["appended"])
        self.assertEqual((plan["expected"]["output"], plan["expected"]["render"]), ("2560x1440", "1712x960"))
        self.assertEqual(plan["describe"]["frame_gen"], 0)

    def test_a_safe_start_and_a_library_that_was_taken_away(self):
        asked = dict(OWNER, frame_warp="1", neural="1", async_compute="1", layer_mips_off_thread="on", texture_pace="on",
                     reflex="on", upscaler_sharpener="rcas")
        root = self.package(settings=asked, declared=EVERY)        # no nvngx_dlssnr.dll: the component is not there
        ctx = self.ctx_for(root)
        with open(os.path.join(root, "cognac-settings.json"), "rb") as f:
            before = f.read()
        plan = runtimes.launch_plan(ctx)
        self.assertIn("neural=1 не передан", " ".join(plan["notes"]))
        self.assertEqual(plan["describe"]["experimental"],
                         ["texture_pace", "frame_warp", "async_compute", "layer_mips_off_thread"])
        normal = fixtures.run_start(plan["argv"], root, self.game)
        self.assertEqual((normal["code"], normal["started"]), (0, True), "the game starts all the same, the feature off")
        self.assertNotIn("COGNAC_NEURAL_RENDERING", normal["env"])
        self.assertEqual((normal["env"]["COGNAC_FRAME_WARP"], normal["env"]["COGNAC_ASYNC_COMPUTE"]), ("1", "1"))
        self.assertEqual(normal["appended"], ["[picture]", "upscaler_sharpener = rcas", "texture_pace = on",
                                              "layer_mips_off_thread = on", "[untested]", "async_compute_enabled = on"])
        safe = runtimes.launch_plan(ctx, safe=True)
        self.assertIn("-SafeMode", safe["argv"], "the shipped script is told: it leaves the experimental rows out itself")
        self.assertNotIn("-Set", safe["argv"])
        self.assertEqual(safe["argv"][safe["argv"].index("-Label") + 1], "cognac-safe")
        self.assertEqual((safe["describe"]["safe"], safe["describe"]["experimental"]), (True, []))
        found = fixtures.run_start(safe["argv"], root, self.game)
        self.assertEqual((found["code"], found["started"]), (0, True), found["err"] or found["out"])
        self.assertEqual(found["env"]["COGNAC_SAFE_MODE"], "1")
        self.assertEqual({variable: found["env"].get(variable, "") for variable in features.EXPERIMENTAL_ENV},
                         features.SAFE_VALUES)
        self.assertEqual(found["env"]["COGNAC_REFLEX"], "on")
        # The experimental rows that are lines of the title's options file are left out too (the title's async
        # compute, the streamed textures made early, the console's pace of textures); what is not experimental is
        # written as chosen.
        self.assertEqual(found["appended"], ["[picture]", "upscaler_sharpener = rcas"])
        self.assertEqual([text for _section, text in safe["expected"]["options"]], ["upscaler_sharpener = rcas"])
        self.assertNotIn("async_compute_enabled = on", found["options"])
        with open(os.path.join(root, "cognac-settings.json"), "rb") as f:
            self.assertEqual(f.read(), before, "a safe start does not rewrite the settings")
        self.assertEqual(runtimes._ve_read(root)["frame_warp"], "1")


if __name__ == "__main__":
    unittest.main()
