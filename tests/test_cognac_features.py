#!/usr/bin/env python3
"""The Cognac runtime's switches in one table (launcher/cognac/backend/features.py) and the files that go with it.

    python -I tests/test_cognac_features.py

Nothing is started. Covered: the table itself (every optional switch off by default, the final mapping feature ->
settings key -> variable or option line); the copy of the table in the shipped runtime-src/package/bin/launch.ps1 is
exactly what features.py prints; cognac-features.json (a missing or broken file declares nothing; the shipped one
declares only what the runtime's source in this checkout has; cognac-runtime.json stays byte for byte what the
released launchers take); the Metro+ options file; what a start sets for a settings file (an old file sets what it
always did; nothing a runtime does not declare; a component that is not installed is not asked for); the forbidden
pairings (Frame Warp with FSR frame generation, with DLSS frame generation unless declared; FSR above 2x); the card's
rules; a safe start; the launcher's -Set for a script of before the table.
"""
from __future__ import annotations

import glob
import importlib.util
import json
import os
import re
import shutil
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
COGNAC = os.path.join(REPO, "launcher", "cognac")
PACKAGE = os.path.join(REPO, "runtime-src", "package")
CRATES = os.path.join(REPO, "runtime-src", "crates")


def load(name: str, path: str):
    module = sys.modules.get(name)
    if module is not None and os.path.normcase(getattr(module, "__file__", "") or "") == os.path.normcase(path):
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


features = load("cognac_features", os.path.join(COGNAC, "backend", "features.py"))

# The owner's settings file of 2026-12-15 (D:\CognacEngine-3060\cognac-settings.json), copied as text: a file of
# before every optional key.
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
EVERY = sorted(features.FEATURES)
# The final table: settings key -> (feature ids, where the value goes). A name is changed in features.py and here.
TABLE = {
    "detail": ((), "COGNAC_CITY_DETAIL"),
    "upscaler_sharpener": (("sharpener-rcas",), "upscaler_sharpener = …"),
    "dlss_reactive_mask": (("dlss-reactive-mask",), "dlss_reactive_mask = …"),
    "anisotropy_all": (("anisotropy-all",), "anisotropy_all = …"),
    "texture_detail": ((), "COGNAC_TEXTURE_DETAIL"),
    "texture_pace": (("texture-pace",), "texture_pace = …"),
    "native_math": ((), "COGNAC_CITY_NATIVE_MATH"),
    "shadow_blocks_fix": ((), "directional_screen_space_shadow_quality = 0; rt_directional_shadows = low; "
                              "shadow_soft_shadows = low"),
    "fast_shaders": (("fast-shaders",), "COGNAC_FAST_SHADERS"),
    "reflex": (("reflex",), "COGNAC_REFLEX"),
    "fg": ((), "COGNAC_FRAME_GENERATION"),
    "fg_gen": ((), "COGNAC_FRAME_GENERATOR"),
    "mfg_unlocker": (("mfg-unlocker",), "COGNAC_MFG_UNLOCKER"),
    "pipeline_prewarm": (("pipeline-prewarm",), "pipeline_prewarm = …"),
    "frame_warp": (("frame-warp",), "COGNAC_FRAME_WARP"),
    "frame_warp_deg": (("frame-warp",), "COGNAC_FRAME_WARP_MAX_DEG"),
    "neural": (("neural-rendering",), "COGNAC_NEURAL_RENDERING"),
    "async_compute": (("async-compute",), "COGNAC_ASYNC_COMPUTE + COGNAC_SUBRENDER_WORKERS=5 + async_compute_enabled = on"),
    "layer_mips_off_thread": (("mips-off-thread",), "layer_mips_off_thread = …"),
    "weather_fix": (("weather-fix", "rain-fix"), "COGNAC_WEATHER_FIX"),
    "game_clock": (("game-clock",), "game_clock = …"),
    "weather": (("weather",), "weather = …"),
    "time": (("time-of-day",), "time_of_day = …"),
}
# Where the runtime's source shows a feature (a file under runtime-src\crates, a pattern in it): the shipped
# cognac-features.json may name only what is found.
SETTINGS_RS = os.path.join("larp-game", "src", "settings.rs")
EVIDENCE = {
    "fg-2x": (SETTINGS_RS, r'key: "frame_generation"[\s\S]{0,700}?c\("2x"'),
    "fg-3x": (SETTINGS_RS, r'key: "frame_generation"[\s\S]{0,700}?c\("3x"'),
    "fg-4x": (SETTINGS_RS, r'key: "frame_generation"[\s\S]{0,700}?c\("4x"'),
    "fg-5x": (SETTINGS_RS, r'key: "frame_generation"[\s\S]{0,700}?c\("5x"'),
    "fg-6x": (SETTINGS_RS, r'key: "frame_generation"[\s\S]{0,700}?c\("6x"'),
    "fg-dlss": (SETTINGS_RS, r'key: "frame_generator"[\s\S]{0,800}?c\("dlss"'),
    "fg-mvfg": (SETTINGS_RS, r'key: "frame_generator"[\s\S]{0,800}?c\("mvfg"'),
    "mfg-unlocker": (os.path.join("larp-gpu", "src", "mfg.rs"), r"COGNAC_MFG_UNLOCKER"),
    "reflex": (SETTINGS_RS, r'env: Some\("COGNAC_REFLEX"\)'),
    "weather-fix": (SETTINGS_RS, r'env: Some\("COGNAC_WEATHER_FIX"\)'),
    "sharpener-rcas": (SETTINGS_RS, r'key: "upscaler_sharpener"'),
    "dlss-reactive-mask": (SETTINGS_RS, r'key: "dlss_reactive_mask"'),
    "anisotropy-all": (SETTINGS_RS, r'key: "anisotropy_all"'),
    "texture-pace": (SETTINGS_RS, r'key: "texture_pace"'),
    "pipeline-prewarm": (SETTINGS_RS, r'key: "pipeline_prewarm"'),
    "game-clock": (SETTINGS_RS, r'key: "game_clock"'),
    "fast-shaders": ("*", r"COGNAC_FAST_SHADERS"),
    "async-compute": ("*", r"COGNAC_ASYNC_COMPUTE"),
    "mips-off-thread": (SETTINGS_RS, r'key: "layer_mips_off_thread"'),
    "frame-warp": ("*", r"COGNAC_FRAME_WARP\b"),
    "neural-rendering": ("*", r"COGNAC_NEURAL_RENDERING"),
    "weather": ("*", r'"COGNAC_WEATHER"'),
    "time-of-day": ("*", r"COGNAC_TIME_OF_DAY"),
}


def env_of(settings: dict, declared=(), **kw) -> dict:
    return dict(features.emitted(settings, declared, **kw)[0])


def lines_of(settings: dict, declared=(), **kw) -> list:
    return features.emitted(settings, declared, **kw)[1]


class TheTable(unittest.TestCase):
    def test_feature_to_key_to_variable_or_option_line(self):
        found = {}
        for row in features.OPTIONAL:
            if row["kind"] == "line":
                to = f"{row['option']} = …"
            elif row["kind"] == "lines":
                to = "; ".join(row["lines"])
            else:
                to = " + ".join([row["env"]] + [f"{n}={v}" for n, v in row["soft"]] + list(row["lines"]))
            found[row["key"]] = (row["needs"], to)
        self.assertEqual(found, TABLE)
        self.assertEqual([r["key"] for r in features.table()], list(TABLE))

    def test_every_optional_switch_is_off_by_default(self):
        off = {"0", "off", "preset", "auto", "default", "nis", "1.9", "1"}
        for row in features.OPTIONAL:
            with self.subTest(key=row["key"]):
                self.assertIn(row["default"], row["values"])
                self.assertIn(row["default"], off)
                self.assertIn(row["kind"], ("flag", "choice", "line", "lines"))
                self.assertTrue(row["label"] and row["hint"])
                self.assertIn(row["group"], features.GROUP_NAMES)
                for need in row["needs"] + tuple(row["value_needs"].values()):
                    self.assertIn(need, features.FEATURES)
        self.assertEqual(features.ROWS["native_math"]["default"], "1", "today's COGNAC_CITY_NATIVE_MATH=1")
        self.assertEqual(features.defaults()["fg"], "off")
        self.assertEqual(features.REQUIRED, ("fg",))
        self.assertEqual(features.EXPERIMENTAL_MAIN,
                         ("dlss_reactive_mask", "anisotropy_all", "texture_pace", "fast_shaders", "mfg_unlocker",
                          "pipeline_prewarm", "frame_warp", "neural", "async_compute", "layer_mips_off_thread", "weather",
                          "time"))
        self.assertEqual(features.EXPERIMENTAL_ENV, ("COGNAC_FAST_SHADERS", "COGNAC_MFG_UNLOCKER", "COGNAC_FRAME_WARP",
                                                     "COGNAC_FRAME_WARP_MAX_DEG", "COGNAC_NEURAL_RENDERING",
                                                     "COGNAC_ASYNC_COMPUTE"),
                         "a row that is a line of the options file has no variable to take away")
        self.assertEqual({name for name, value in features.SAFE_VALUES.items() if value}, {"COGNAC_MFG_UNLOCKER"},
                         "the runtime takes an unlocker by itself while its variable is not there: it is told 0")
        self.assertNotIn("спериментальн", features.ROWS["weather_fix"]["hint"], "its row is not marked so")
        # Every new row of Metro+ is experimental but its filter: RCAS is a sharpening filter like the other one.
        self.assertEqual(set(features.PROFILE_EXTRAS["metro-plus"]) - set(features.EXPERIMENTAL), {"upscaler_sharpener"})
        self.assertNotIn("layer_mips_off_thread", features.PROFILE_EXTRAS["metro-plus"], "not part of Metro+")
        self.assertEqual(features.ROWS["frame_warp_deg"]["values"][0], "1.0")
        self.assertEqual(features.ROWS["frame_warp_deg"]["values"][-1], "4.0")
        self.assertEqual(len(features.ROWS["frame_warp_deg"]["values"]), 31)
        variables = [row["env"] for row in features.OPTIONAL if row["env"]]
        self.assertEqual(len(variables), len(set(variables)))

    def test_a_settings_file_of_before_the_table_sets_what_it_always_did(self):
        for declared in ((), EVERY):
            with self.subTest(declared=bool(declared)):
                env, lines, notes = features.emitted(OWNER, declared)
                self.assertEqual(env, [("COGNAC_TEXTURE_DETAIL", "0"), ("COGNAC_FRAME_GENERATION", "off")])
                self.assertEqual((lines, notes), ([], []))
        found = features.predict(OWNER, ())
        self.assertEqual(found["env"], {
            "COGNAC_RESOLUTION": "2560x1440", "COGNAC_UPSCALER": "dlss", "COGNAC_UPSCALER_SCALE": "0.667",
            "COGNAC_DLSS_PRESET": "K", "COGNAC_SHARPENING": "0.4", "COGNAC_ANISOTROPY": "16x",
            "COGNAC_DISPLAY_MODE": "borderless", "COGNAC_FRAME_RATE": "120", "COGNAC_KEPT_MIPS_MB": "2560",
            "COGNAC_WARM_MANIFEST": "1", "COGNAC_DS_TRIGGERS": "1", "COGNAC_PROMPTS": "auto",
            "COGNAC_CONTROLS": "mnk", "COGNAC_MFG_UNLOCKER": "0", "COGNAC_CITY_NATIVE_MATH": "1",
            "COGNAC_TEXTURE_DETAIL": "0", "COGNAC_FRAME_GENERATION": "off"})
        self.assertNotIn("COGNAC_CITY_DETAIL", found["env"], "no profile turns the City Detail filter on any more")
        self.assertEqual((found["preset"], found["output"], found["render"]), ("settings-metro.ini", "2560x1440", "1712x960"))
        self.assertEqual(found["arguments"], ["--console", "series-s", "--", "-skipToIIS"])
        self.assertEqual(features.experimental_on(found), [])
        for name in features.EXPERIMENTAL_ENV + (features.SAFE_ENV,):
            self.assertIn(found["env"].get(name), (None, "0"), name)

    def test_the_render_size(self):
        self.assertEqual(features.render_size("2560x1440", "0.667"), "1712x960")
        self.assertEqual(features.render_size("1920x1080", "0.667"), "1280x720")
        self.assertEqual(features.render_size("1920x1080", "0.5"), "960x544")
        self.assertEqual(features.render_size("3840x2160", "0.5"), "1920x1088")
        self.assertIsNone(features.render_size("big", "0.5"))
        self.assertIsNone(features.predict(dict(OWNER, upscaler="off"), ())["render"])


class ShippedFiles(unittest.TestCase):
    def test_the_script_holds_exactly_the_table_features_py_prints(self):
        with open(os.path.join(PACKAGE, "bin", "launch.ps1"), encoding="utf-8", newline="") as f:
            script = f.read().replace("\r\n", "\n")
        start, end = script.index(features.MARK_BEGIN), script.index(features.MARK_END) + len(features.MARK_END)
        self.assertEqual(script[start:end], features.ps1_block(),
                         "paste the output of `python -I launcher\\cognac\\backend\\features.py` into launch.ps1")
        self.assertEqual(features.script_keys(script), set(features.KEYS))
        self.assertFalse(features.forces_city_detail(script))
        self.assertIn("'cognac-features.json'", script)
        self.assertIn("[switch]$SafeMode", script)

    def test_the_runtime_manifest_stays_what_released_launchers_take(self):
        with open(os.path.join(PACKAGE, "cognac-runtime.json"), "rb") as f:
            self.assertEqual(f.read(), b'{\n  "format": 1,\n  "runtime": "Cognac"\n}\n')

    def test_the_shipped_feature_file_names_only_what_the_source_has(self):
        found = features.read_features(PACKAGE)
        self.assertEqual(found["state"], "ok")
        self.assertEqual((found["label"], found["experimental"]), (None, False))
        with open(os.path.join(PACKAGE, "cognac-features.json"), encoding="utf-8") as f:
            raw = json.load(f)
        self.assertEqual(set(raw), {"format", "features"})
        self.assertEqual(found["features"], raw["features"])
        self.assertEqual(len(set(found["features"])), len(found["features"]))
        for name in found["features"]:
            self.assertIn(name, features.FEATURES)
        self.assertLessEqual({"fg-2x", "fg-3x", "fg-4x", "fg-5x", "fg-6x", "fg-dlss", "fg-mvfg", "reflex", "weather-fix"},
                             set(found["features"]))
        if not os.path.isdir(CRATES):
            self.skipTest("no runtime-src\\crates in this checkout")
        texts: dict = {}

        def text_of(rel: str) -> str:
            if rel not in texts:
                paths = ([os.path.join(CRATES, rel)] if rel != "*" else
                         glob.glob(os.path.join(CRATES, "*", "src", "**", "*.rs"), recursive=True)
                         + glob.glob(os.path.join(REPO, "runtime-src", "apps", "*", "src", "**", "*.rs"), recursive=True))
                parts = []
                for path in paths:
                    try:
                        with open(path, encoding="utf-8", errors="replace") as f:
                            parts.append(f.read())
                    except OSError:
                        pass
                texts[rel] = "\n".join(parts)
            return texts[rel]

        missing = [name for name in found["features"]
                   if name not in EVIDENCE or re.search(EVIDENCE[name][1], text_of(EVIDENCE[name][0])) is None]
        self.assertEqual(missing, [], "cognac-features.json names features the runtime's source here does not have")

    def test_metro_plus_is_metro_with_the_new_rows(self):
        presets = os.path.join(PACKAGE, "tools", "presets")
        with open(os.path.join(presets, "settings-metro.ini"), encoding="ascii") as f:
            metro = [line for line in f.read().splitlines() if line and not line.startswith(";")]
        with open(os.path.join(presets, "settings-metro-plus.ini"), encoding="ascii") as f:
            text = f.read()
        plus = [line for line in text.splitlines() if line and not line.startswith(";")]
        extras = [f"{features.ROWS[key]['option']} = {value}" for key, value in features.PROFILE_EXTRAS["metro-plus"].items()
                  if features.ROWS[key]["kind"] == "line"]
        self.assertEqual(extras, ["upscaler_sharpener = rcas", "dlss_reactive_mask = on", "anisotropy_all = on",
                                  "texture_pace = on", "pipeline_prewarm = 1024"])
        expected = [("object_detail_distance = 1" if line == "object_detail_distance = 0.75" else line) for line in metro]
        self.assertEqual([line for line in plus if line not in extras], expected)
        self.assertEqual([line for line in plus if line in extras], extras)
        picture = text[text.index("[picture]"):text.index("[untested]")]
        for line in extras:
            self.assertIn(line, picture, "the layer's picture rows stand under [picture]")
        self.assertIn("not verified in the game yet", text)
        self.assertEqual(features.preset_file({"profile": "metro-plus"}), "settings-metro-plus.ini")
        self.assertEqual(features.PROFILE_EXTRAS["metro-plus"]["fast_shaders"], "1")
        self.assertIn("ещё не проверен в игре", features.METRO_PLUS_NOTE)
        self.assertIn("F10", features.METRO_PLUS_NOTE)
        # anisotropy_all is read when the title writes its samplers, at the start: nowhere is it said to be live.
        for words in (text.split("[")[0], features.ROWS["anisotropy_all"]["hint"], features.METRO_PLUS_NOTE):
            self.assertRegex(words, "read at the start|со следующего запуска|только после перезапуска")
        # The start script knows the same rows (it takes them out where another profile stands in for Metro+ once).
        with open(os.path.join(PACKAGE, "bin", "launch.ps1"), encoding="utf-8") as f:
            rows = re.search(r"\$plusRows = '([^']+)'", f.read())[1]
        self.assertEqual(dict(row.split("=") for row in rows.split("|")), features.PROFILE_EXTRAS["metro-plus"])


class TheFeatureFile(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac-features-")

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def write(self, data: bytes) -> dict:
        with open(os.path.join(self.tmp, features.FEATURES_FILE), "wb") as f:
            f.write(data)
        return features.read_features(self.tmp)

    def test_a_missing_or_broken_file_declares_nothing(self):
        self.assertEqual(features.read_features(self.tmp)["state"], "missing")
        self.assertEqual(features.read_features(self.tmp)["features"], [])
        self.assertEqual(features.read_features(None)["features"], [])
        for bad in (b"", b"{ not json", b"[]", b'{"format": 2, "features": ["reflex"]}', b'{"features": ["reflex"]}',
                    b'{"format": 1, "features": "reflex"}', b"\xff\xfe\x00"):
            found = self.write(bad)
            self.assertEqual((found["state"], found["features"], found["experimental"]), ("broken", [], False), bad)
        self.assertEqual(sorted(os.listdir(self.tmp)), [features.FEATURES_FILE], "the file is never renamed or replaced")

    def test_what_a_file_says(self):
        found = self.write(json.dumps({"format": 1, "features": ["frame-warp", "fg-3x", 7, "Not A Name", "x" * 60],
                                       "label": " Cognac Next ", "experimental": True}).encode())
        self.assertEqual(found, {"features": ["frame-warp", "fg-3x"], "label": "Cognac Next", "experimental": True,
                                 "state": "ok", "path": os.path.join(self.tmp, features.FEATURES_FILE)})
        with_bom = self.write(b"\xef\xbb\xbf" + b'{"format": 1, "features": ["reflex"], "experimental": "yes"}')
        self.assertEqual((with_bom["state"], with_bom["features"], with_bom["experimental"]), ("ok", ["reflex"], False))
        self.assertEqual(self.write(b'{"format": 1}')["state"], "ok")


class WhatAStartSets(unittest.TestCase):
    def test_nothing_a_runtime_does_not_declare(self):
        asked = dict(OWNER, frame_warp="1", frame_warp_deg="2.5", neural="1", reflex="on", weather_fix="1",
                     weather="rain", time="night", game_clock="on", upscaler_sharpener="rcas", fast_shaders="1",
                     async_compute="1", mfg_unlocker="1", fg="4x", pipeline_prewarm="1024")
        env, lines, notes = features.emitted(asked, ())
        self.assertEqual(env, [("COGNAC_TEXTURE_DETAIL", "0"), ("COGNAC_FRAME_GENERATION", "off")])
        self.assertEqual(lines, [])
        self.assertTrue(notes)
        self.assertEqual(features.problems(OWNER, ()), [])
        self.assertTrue(features.problems(asked, ()))
        info = features.availability((), asked)
        for key in ("frame_warp", "neural", "reflex", "weather", "time", "game_clock", "fast_shaders", "async_compute"):
            self.assertFalse(info[key]["available"], key)
            self.assertTrue(info[key]["reason"], key)
        self.assertEqual(info["weather"]["reason"], "В этом рантайме нет выбора погоды и времени.")
        self.assertEqual(info["time"]["reason"], "В этом рантайме нет выбора погоды и времени.")
        self.assertIn("cognac-features.json", info["frame_warp"]["reason"])
        for key in ("detail", "texture_detail", "native_math", "shadow_blocks_fix", "fg", "fg_gen"):
            self.assertTrue(info[key]["available"], key)
        self.assertEqual(features.choices(())["fg"], ["off", "2x"])
        self.assertEqual(features.choices(())["fg_gen"], ["auto", "fsr"])
        self.assertEqual(features.choices(())["frame_warp"], ["0"])
        self.assertEqual(features.choices(EVERY)["fg"], ["off", "2x", "3x", "4x", "5x", "6x"])

    def test_declared_switches_reach_the_runtime(self):
        asked = dict(OWNER, frame_warp="1", frame_warp_deg="2.5", neural="1", reflex="boost", weather_fix="1",
                     detail="1", texture_detail="2", native_math="0", fast_shaders="1")
        env = env_of(asked, EVERY)
        self.assertEqual(env, {"COGNAC_CITY_DETAIL": "1", "COGNAC_TEXTURE_DETAIL": "2", "COGNAC_CITY_NATIVE_MATH": "0",
                               "COGNAC_FAST_SHADERS": "1", "COGNAC_REFLEX": "boost", "COGNAC_FRAME_GENERATION": "off",
                               "COGNAC_FRAME_WARP": "1", "COGNAC_FRAME_WARP_MAX_DEG": "2.5",
                               "COGNAC_NEURAL_RENDERING": "1", "COGNAC_WEATHER_FIX": "1"})
        self.assertNotIn("COGNAC_FRAME_WARP_MAX_DEG", env_of(dict(OWNER, frame_warp_deg="3.0"), EVERY),
                         "the reach is passed only while Frame Warp is on")
        self.assertEqual(env_of(dict(OWNER, frame_warp="1"), EVERY)["COGNAC_FRAME_WARP_MAX_DEG"], "1.9")
        self.assertEqual(env_of(dict(OWNER, reflex="preset"), EVERY).get("COGNAC_REFLEX"), None)
        self.assertEqual(env_of(dict(OWNER, frame_warp_deg="9.9", frame_warp="1"), EVERY)["COGNAC_FRAME_WARP_MAX_DEG"], "1.9")

    def test_option_lines_are_written_only_for_keys_the_file_holds(self):
        self.assertEqual(lines_of(OWNER, EVERY), [])
        held = dict(OWNER, upscaler_sharpener="nis", dlss_reactive_mask="off", anisotropy_all="on", texture_pace="off",
                    pipeline_prewarm="2048", game_clock="on")
        self.assertEqual(lines_of(held, EVERY), [
            ("picture", "upscaler_sharpener = nis"), ("picture", "dlss_reactive_mask = off"),
            ("picture", "anisotropy_all = on"), ("picture", "texture_pace = off"),
            ("picture", "pipeline_prewarm = 2048"), ("picture", "game_clock = on")])
        self.assertEqual(lines_of(held, ["anisotropy-all"]), [("picture", "anisotropy_all = on")])
        self.assertEqual(lines_of(dict(OWNER, shadow_blocks_fix="1"), ()), [
            ("untested", "directional_screen_space_shadow_quality = 0"), ("untested", "rt_directional_shadows = low"),
            ("untested", "shadow_soft_shadows = low")])
        self.assertEqual(lines_of(dict(OWNER, shadow_blocks_fix="0"), ()), [])

    def test_metro_plus_brings_its_extras_and_leaving_it_takes_them_off(self):
        self.assertEqual(features.profile_extras("metro-plus", EVERY), features.PROFILE_EXTRAS["metro-plus"])
        self.assertEqual(features.profile_extras("metro-plus", ["sharpener-rcas"]), {"upscaler_sharpener": "rcas"})
        self.assertEqual(features.profile_extras("metro-plus", ()), {})
        self.assertEqual(features.profile_extras("metro", EVERY), {})
        back = features.profile_extras("metro", EVERY, previous="metro-plus")
        self.assertEqual(back, {key: features.ROWS[key]["default"] for key in features.PROFILE_EXTRAS["metro-plus"]})
        self.assertEqual(features.profile_missing("metro-plus", EVERY), [])
        self.assertEqual(len(features.profile_missing("metro-plus", ())), 6)
        # The script's own start of a file that names the profile and nothing else: fast shaders on where declared.
        bare = dict(OWNER, profile="metro-plus")
        self.assertEqual(env_of(bare, EVERY).get("COGNAC_FAST_SHADERS"), "1")
        self.assertIsNone(env_of(bare, ()).get("COGNAC_FAST_SHADERS"))
        self.assertIsNone(env_of(dict(bare, fast_shaders="0"), EVERY).get("COGNAC_FAST_SHADERS"), "the key decides")
        self.assertEqual(features.predict(bare, EVERY)["preset"], "settings-metro-plus.ini")

    def test_async_compute(self):
        on = dict(OWNER, async_compute="1")
        env, lines, notes = features.emitted(on, ["async-compute"])
        self.assertEqual(dict(env)["COGNAC_ASYNC_COMPUTE"], "1")
        self.assertEqual(dict(env)["COGNAC_SUBRENDER_WORKERS"], "5")
        self.assertEqual(lines, [("untested", "async_compute_enabled = on")])
        self.assertEqual(features.emitted(on, ())[1], [])
        safe = features.emitted(on, ["async-compute"], safe=True)
        self.assertNotIn("COGNAC_ASYNC_COMPUTE", dict(safe[0]))
        self.assertEqual(safe[1], [])
        root = tempfile.mkdtemp(prefix="cognac-features-")
        try:
            with open(os.path.join(root, "user.env"), "w", encoding="utf-8") as f:
                f.write("# mine\nLARP_SUBRENDER_WORKERS = 8\nCOGNAC_X=\"a b\"\nCOGNAC_GONE=1\nCOGNAC_GONE=\nnot a line\n")
            self.assertEqual(features.user_env(root), {"COGNAC_SUBRENDER_WORKERS": "8", "COGNAC_X": "a b"})
            env, _lines, notes = features.emitted(on, ["async-compute"], root=root)
            self.assertNotIn("COGNAC_SUBRENDER_WORKERS", dict(env), "the player's own thread count stays")
            self.assertIn("6 и более потоках", " ".join(notes))
        finally:
            shutil.rmtree(root, ignore_errors=True)
        self.assertEqual(features.user_env(None), {})


class FrameGeneration(unittest.TestCase):
    def test_multipliers_and_generators(self):
        every = EVERY
        self.assertEqual(env_of(dict(OWNER, fg="2x"), ()), {"COGNAC_TEXTURE_DETAIL": "0", "COGNAC_FRAME_GENERATION": "2x",
                                                           "COGNAC_FRAME_GENERATOR": "fsr"})
        for multiplier in ("3x", "4x", "5x", "6x"):
            env = env_of(dict(OWNER, fg=multiplier), every)
            self.assertEqual((env["COGNAC_FRAME_GENERATION"], env["COGNAC_FRAME_GENERATOR"]), (multiplier, "mvfg"))
            self.assertEqual(env_of(dict(OWNER, fg=multiplier), ["fg-mvfg"])["COGNAC_FRAME_GENERATION"], "off",
                             "a multiplier the runtime does not declare")
            self.assertEqual(env_of(dict(OWNER, fg=multiplier), ["fg-" + multiplier])["COGNAC_FRAME_GENERATION"], "off",
                             "no generator for it")
            self.assertEqual(env_of(dict(OWNER, fg=multiplier, fg_gen="fsr"), every)["COGNAC_FRAME_GENERATION"], "off")
        self.assertEqual(env_of(dict(OWNER, fg="2x", fg_gen="mvfg"), every)["COGNAC_FRAME_GENERATOR"], "mvfg")
        self.assertEqual(env_of(dict(OWNER, fg="2x", fg_gen="dlss"), every)["COGNAC_FRAME_GENERATOR"], "dlss")
        self.assertEqual(env_of(dict(OWNER, fg="2x", fg_gen="dlss"), ())["COGNAC_FRAME_GENERATOR"], "fsr")
        self.assertNotIn("COGNAC_FRAME_GENERATOR", env_of(dict(OWNER, fg="off", fg_gen="mvfg"), every))
        self.assertEqual(features.generator({"fg": "2x"}), "fsr")
        self.assertEqual(features.generator({"fg": "4x"}), "mvfg")
        self.assertEqual(features.generator({"fg": "4x", "fg_gen": "dlss"}), "dlss")
        info = features.availability(every, {"fg_gen": "fsr"})
        self.assertIn("FSR создаёт один кадр", info["fg"]["values"]["3x"])
        self.assertIsNone(info["fg"]["values"]["2x"])
        self.assertIn("fg-mvfg", features.availability(["fg-3x"], {})["fg"]["values"]["3x"])
        self.assertIn("FSR создаёт один кадр", features.availability(every, {"fg": "4x"})["fg_gen"]["values"]["fsr"])
        self.assertTrue(features.problems(dict(OWNER, fg="3x", fg_gen="fsr"), every))
        self.assertEqual(features.problems(dict(OWNER, fg="6x"), every), [])
        self.assertIn("4× и 6×", features.ROWS["fg"]["hint"])
        self.assertIn("Базовый FPS", features.ROWS["fg"]["hint"])

    def test_the_card_decides_dlss_frame_generation_and_the_unlocker(self):
        every = EVERY
        ada = features.availability(every, {}, {"class": "rtx40", "vendor": "nvidia"})
        self.assertIsNone(ada["fg_gen"]["values"]["dlss"])
        self.assertFalse(ada["mfg_unlocker"]["available"])
        ampere = features.availability(every, {}, {"class": "rtx30", "vendor": "nvidia"})
        self.assertIn("только через MFG-Unlocker", ampere["fg_gen"]["values"]["dlss"])
        self.assertTrue(ampere["mfg_unlocker"]["available"])
        unlocked = features.availability(every, {"mfg_unlocker": "1"}, {"class": "rtx30", "vendor": "nvidia"})
        self.assertIsNone(unlocked["fg_gen"]["values"]["dlss"])
        radeon = features.availability(every, {}, {"class": "radeon", "vendor": "amd"})
        self.assertIn("GeForce RTX", radeon["fg_gen"]["values"]["dlss"])
        self.assertIsNone(radeon["fg_gen"]["values"]["mvfg"], "MVFG runs on any card")
        self.assertIn("NVIDIA", radeon["reflex"]["values"]["on"])
        self.assertIsNone(radeon["reflex"]["values"]["off"])
        for key in ("frame_warp", "neural", "mfg_unlocker", "shadow_blocks_fix"):
            self.assertFalse(radeon[key]["available"], key)
        unknown = features.availability(every, {}, {"class": None, "vendor": None})
        self.assertIsNone(unknown["fg_gen"]["values"]["dlss"], "a card that is not known refuses nothing")
        self.assertTrue(features.problems(dict(OWNER, fg="2x", fg_gen="dlss"), every, {"class": "rtx30", "vendor": "nvidia"}))
        self.assertEqual(features.problems(dict(OWNER, fg="2x", fg_gen="dlss", mfg_unlocker="1"), every,
                                           {"class": "rtx30", "vendor": "nvidia"}), [])
        self.assertIn("RTX 4090", features.ROWS["mfg_unlocker"]["hint"])
        self.assertIn("вторая папка кэша", features.ROWS["mfg_unlocker"]["hint"])

    def test_a_component_that_is_not_installed_is_not_asked_for(self):
        root = tempfile.mkdtemp(prefix="cognac-features-")
        try:
            asked = dict(OWNER, neural="1", mfg_unlocker="1")
            declared = ["neural-rendering", "mfg-unlocker"]
            env, _lines, notes = features.emitted(asked, declared, root=root)
            self.assertNotIn("COGNAC_NEURAL_RENDERING", dict(env))
            self.assertEqual(dict(env).get("COGNAC_MFG_UNLOCKER"), None)
            self.assertEqual(len(notes), 2)
            self.assertFalse(features.availability(declared, asked, {"root": root})["neural"]["available"])
            self.assertIn("Компоненты", features.availability(declared, asked, {"root": root})["neural"]["reason"])
            for rel in ("dlss-nr-compat\\nvngx_dlssnr.dll", "mfg\\MFGUnlocker.dll"):
                os.makedirs(os.path.dirname(os.path.join(root, "bin", rel)), exist_ok=True)
                with open(os.path.join(root, "bin", rel), "wb") as f:
                    f.write(b"x")
            env = env_of(asked, declared, root=root)
            self.assertEqual((env["COGNAC_NEURAL_RENDERING"], env["COGNAC_MFG_UNLOCKER"]), ("1", "1"))
            self.assertTrue(features.availability(declared, asked, {"root": root})["neural"]["available"])
        finally:
            shutil.rmtree(root, ignore_errors=True)


class FrameWarp(unittest.TestCase):
    def test_pairings(self):
        base = ["frame-warp", "fg-dlss", "fg-mvfg", "fg-3x"]
        warp = dict(OWNER, frame_warp="1")
        # With DLSS Super Resolution alone: always.
        self.assertIsNone(features.warp_conflict(warp, base))
        self.assertEqual(env_of(warp, base)["COGNAC_FRAME_WARP"], "1")
        # With FSR frame generation: never.
        fsr = dict(warp, fg="2x")
        self.assertIn("FSR", features.warp_conflict(fsr, base + ["frame-warp-with-dlss-fg"]))
        self.assertNotIn("COGNAC_FRAME_WARP", env_of(fsr, base))
        self.assertEqual(env_of(fsr, base)["COGNAC_FRAME_GENERATION"], "2x")
        self.assertIn("XeSS", features.warp_conflict(dict(fsr, fg_gen="xess"), base))
        # With DLSS frame generation: only when the runtime declares it.
        dlss = dict(warp, fg="2x", fg_gen="dlss")
        self.assertIn("frame-warp-with-dlss-fg", features.warp_conflict(dlss, base))
        self.assertNotIn("COGNAC_FRAME_WARP", env_of(dlss, base))
        self.assertIsNone(features.warp_conflict(dlss, base + ["frame-warp-with-dlss-fg"]))
        self.assertEqual(env_of(dlss, base + ["frame-warp-with-dlss-fg"])["COGNAC_FRAME_WARP"], "1")
        # MVFG: the same rule under its own name.
        mvfg = dict(warp, fg="3x")
        self.assertIsNotNone(features.warp_conflict(mvfg, base))
        self.assertIsNone(features.warp_conflict(mvfg, base + ["frame-warp-with-mvfg-fg"]))
        self.assertTrue(features.problems(fsr, base))
        self.assertEqual(features.problems(warp, base), [])

    def test_the_reason_is_shown_before_the_switch_is_touched(self):
        base = ["frame-warp", "fg-dlss", "fg-mvfg"]
        with_fg = features.availability(base, dict(OWNER, fg="2x"))
        self.assertTrue(with_fg["frame_warp"]["available"])
        self.assertIn("FSR", with_fg["frame_warp"]["blocked"])
        with_warp = features.availability(base, dict(OWNER, frame_warp="1"))
        self.assertIn("FSR", with_warp["fg"]["values"]["2x"])
        self.assertNotIn("blocked", features.availability(base, OWNER)["frame_warp"])
        self.assertIn("70 FPS", features.ROWS["frame_warp"]["hint"])
        self.assertIn("нет данных до замера", features.ROWS["neural"]["hint"])
        self.assertIn("Экспериментально", features.ROWS["neural"]["hint"])
        self.assertIn("не Reflex 2 Frame Warp", features.ROWS["reflex"]["hint"])


class DlssGenerationOnRtx40(unittest.TestCase):
    def test_more_than_2x_is_refused_with_the_way_named(self):
        ada, blackwell = ({"class": name, "vendor": "nvidia"} for name in ("rtx40", "rtx50"))
        by_dlss = features.availability(EVERY, dict(OWNER, fg="2x", fg_gen="dlss"), ada)["fg"]["values"]
        self.assertIsNone(by_dlss["2x"])
        for value in features.HIGH_MULTIPLIERS:
            self.assertIn("MVFG", by_dlss[value])
        high = features.availability(EVERY, dict(OWNER, fg="4x", fg_gen="mvfg"), ada)
        self.assertEqual((high["fg"]["values"]["4x"], high["fg_gen"]["values"]["mvfg"]), (None, None))
        self.assertIn("RTX 40", high["fg_gen"]["values"]["dlss"])
        self.assertTrue(features.problems(dict(OWNER, fg="4x", fg_gen="dlss"), EVERY, ada))
        self.assertEqual(features.problems(dict(OWNER, fg="4x", fg_gen="dlss"), EVERY, blackwell), [])


class SafeStart(unittest.TestCase):
    def test_a_safe_start_leaves_the_experimental_features_out(self):
        asked = dict(OWNER, frame_warp="1", frame_warp_deg="3.0", neural="1", async_compute="1", reflex="on", fg="2x",
                     fg_gen="dlss", layer_mips_off_thread="on", texture_pace="on")
        usual = features.predict(asked, EVERY)
        self.assertEqual(features.experimental_on(usual),
                         ["texture_pace", "frame_warp", "neural", "async_compute", "layer_mips_off_thread"])
        self.assertIn(("picture", "layer_mips_off_thread = on"), usual["options"])
        safe = features.predict(asked, EVERY, safe=True)
        env = safe["env"]
        self.assertEqual({name: env.get(name, "") for name in features.EXPERIMENTAL_ENV}, features.SAFE_VALUES)
        self.assertEqual(env[features.SAFE_ENV], "1")
        self.assertEqual((env["COGNAC_REFLEX"], env["COGNAC_FRAME_GENERATION"]), ("on", "2x"), "the rest is as chosen")
        self.assertEqual(safe["options"], [], "the experimental rows' own option lines are left out too")
        self.assertEqual(features.predict(dict(asked, upscaler_sharpener="rcas"), EVERY, safe=True)["options"],
                         [("picture", "upscaler_sharpener = rcas")], "a row that is not experimental stays")
        self.assertEqual(features.experimental_on(safe), [])
        with open(os.path.join(PACKAGE, "bin", "launch.ps1"), encoding="utf-8") as f:
            script = f.read()
        # The shipped script has -SafeMode and does it itself (the launcher passes that switch): nothing by -Set.
        self.assertTrue(features.script_safe(script))
        words, notes = features.set_words(asked, EVERY, script, safe=True)
        self.assertEqual(words, [])
        self.assertIn("настройки не изменены", " ".join(notes))
        # A script of before -SafeMode is handed the variables.
        self.assertFalse(features.script_safe(None))
        self.assertFalse(features.script_safe("param([switch]$SeriesS)"))
        old_script = features.set_words(asked, EVERY, None, safe=True)[0]
        self.assertEqual(old_script[0], "COGNAC_SAFE_MODE=1")
        self.assertEqual(set(old_script[1:1 + len(features.EXPERIMENTAL_ENV)]),
                         {f"{name}={value}" for name, value in features.SAFE_VALUES.items()})
        self.assertIn("COGNAC_REFLEX=on", old_script)
        self.assertEqual(asked["frame_warp"], "1", "the settings given are not changed")

    def test_the_third_party_unlocker_is_off_in_a_safe_start_in_words(self):
        # It is third-party code in the game's process. The runtime loads one it finds under bin\\mfg by itself while
        # COGNAC_MFG_UNLOCKER is not set, and its F10 menu's file may hold it on: a safe start says 0.
        asked = dict(OWNER, fg="2x", fg_gen="dlss", mfg_unlocker="1")
        usual = features.predict(asked, EVERY)
        self.assertEqual((usual["env"]["COGNAC_MFG_UNLOCKER"], features.experimental_on(usual)), ("1", ["mfg_unlocker"]))
        safe = features.predict(asked, EVERY, safe=True)
        self.assertEqual((safe["env"]["COGNAC_MFG_UNLOCKER"], features.experimental_on(safe)), ("0", []))
        off = features.predict(dict(asked, mfg_unlocker="0"), EVERY)
        self.assertEqual((off["env"]["COGNAC_MFG_UNLOCKER"], features.experimental_on(off)), ("0", []),
                         "every start says it, and 0 is not an experiment")
        with open(os.path.join(PACKAGE, "bin", "launch.ps1"), encoding="utf-8") as f:
            script = f.read()
        self.assertIn("mfg_unlocker", features.script_experimental(script))
        # A script that has -SafeMode and does not count the unlocker among its experimental rows (Cognac Next's, or a
        # package of before): the word comes from the launcher.
        own = script.replace("files = 'mfg\\MFGUnlocker.dll'; profiles = ''; soft = ''; experimental = '1'",
                             "files = 'mfg\\MFGUnlocker.dll'; profiles = ''; soft = ''; experimental = '0'")
        self.assertNotEqual(own, script)
        self.assertEqual(features.set_words(asked, EVERY, own, safe=True)[0], ["COGNAC_MFG_UNLOCKER=0"])
        self.assertEqual(features.set_words(asked, EVERY, script, safe=True)[0], [])

    def test_a_safe_start_takes_metro_for_metro_plus(self):
        # The options file of Metro+ turns the experimental rows on by itself: leaving the appended lines out is not enough.
        extras = features.PROFILE_EXTRAS["metro-plus"]
        by_name = dict(OWNER, profile="metro-plus")
        saved = dict(OWNER, profile="metro-plus", sharp="1", **extras)
        new = ["dlss_reactive_mask", "anisotropy_all", "texture_pace", "fast_shaders", "pipeline_prewarm"]
        for name, settings in (("its name only", by_name), ("as the launcher saves it", saved)):
            with self.subTest(file=name):
                usual = features.predict(settings, EVERY)
                self.assertEqual((usual["profile"], usual["preset"]), ("metro-plus", "settings-metro-plus.ini"))
                self.assertEqual(features.experimental_on(usual), new, "so a start that failed offers the safe one")
                safe = features.predict(settings, EVERY, safe=True)
                self.assertEqual((safe["profile"], safe["preset"]), ("metro", "settings-metro.ini"))
                self.assertEqual(features.experimental_on(safe), [])
                self.assertEqual(settings["profile"], "metro-plus", "the settings given are not changed")
        # RCAS is no experimental row: chosen in the file it stays, with the sharpness made for it. By the profile's
        # name alone it goes with the profile, and a sharpness made for it goes back to NIS's scale.
        kept = features.predict(saved, EVERY, safe=True)
        self.assertEqual((kept["options"], kept["env"]["COGNAC_SHARPENING"]), ([("picture", "upscaler_sharpener = rcas")], "1"))
        for held, wanted in (("1", "0.4"), ("0.8", "0.3"), ("0.6", "0.6"), ("0.4", "0.4")):
            found = features.predict(dict(by_name, sharp=held), EVERY, safe=True)
            self.assertEqual((found["options"], found["env"]["COGNAC_SHARPENING"]), ([], wanted), held)
        # A row switched off by hand is not passed, whatever the profile's own options file says.
        self.assertNotIn("anisotropy_all", features.experimental_on(features.predict(dict(saved, anisotropy_all="off"), EVERY)))
        # Any other profile is left as it is, the player's own sharpness too.
        self.assertIs(features.safe_settings(OWNER), OWNER)
        self.assertEqual(features.predict(dict(OWNER, sharp="1"), EVERY, safe=True)["env"]["COGNAC_SHARPENING"], "1")


class WhatAPackagesScriptTakes(unittest.TestCase):
    OLD = ("        $allowed = @{\n"
           "            profile='metro|clear|quality|balanced|performance|stable25|city|classic'; console='series-s|series-x'\n"
           "            sharp='0|0.2|0.3|0.4|0.5|0.6'; fg='off|2x'; af='8x|16x'\n"
           "        }\n        foreach ($key in $allowed.Keys) { }\n")
    OURS = {"profile": ["metro", "metro-plus", "clear"], "sharp": ["0", "0.4", "0.6", "0.8", "1"],
            "fg": ["off", "2x", "3x"], "af": ["8x", "16x"], "upscaler_sharpener": ["nis", "rcas"]}

    def test_the_lists_are_cut_to_the_script_s_own(self):
        self.assertEqual(features.script_allowed(self.OLD),
                         {"profile": ["metro", "clear", "quality", "balanced", "performance", "stable25", "city", "classic"],
                          "console": ["series-s", "series-x"], "sharp": ["0", "0.2", "0.3", "0.4", "0.5", "0.6"],
                          "fg": ["off", "2x"], "af": ["8x", "16x"]})
        self.assertEqual(features.base_choices(self.OURS, self.OLD),
                         {"profile": ["metro", "clear"], "sharp": ["0", "0.4", "0.6"], "fg": ["off", "2x"],
                          "af": ["8x", "16x"], "upscaler_sharpener": ["nis", "rcas"]})
        with open(os.path.join(PACKAGE, "bin", "launch.ps1"), encoding="utf-8") as f:
            shipped = f.read()
        self.assertEqual(features.base_choices(self.OURS, shipped), self.OURS, "the shipped script takes them all")
        self.assertEqual(features.script_allowed(shipped)["sharp"], ["0", "0.2", "0.3", "0.4", "0.5", "0.6", "0.8", "1"])
        self.assertNotIn("fg", features.script_allowed(shipped), "checked by the table there")
        # A script that cannot be read is taken as one of before the newer values.
        for text in (None, "", "param()"):
            self.assertEqual(features.script_allowed(text), {})
            cut = features.base_choices(self.OURS, text)
            self.assertEqual((cut["profile"], cut["sharp"], cut["fg"]), (["metro", "clear"], ["0", "0.4", "0.6"], ["off", "2x", "3x"]))

    def test_a_line_of_the_options_file_needs_a_script_that_writes_it(self):
        old = features.availability(EVERY, OWNER, {"script_keys": set()})
        for key in ("shadow_blocks_fix", "upscaler_sharpener", "texture_pace", "async_compute", "layer_mips_off_thread", "game_clock"):
            self.assertFalse(old[key]["available"], key)
            self.assertIn("не дописывает строки", old[key]["reason"])
        for key in ("detail", "texture_detail", "native_math", "reflex", "fg", "frame_warp"):
            self.assertTrue(old[key]["available"], key + ": a variable is handed over for one start")
        new = features.availability(EVERY, OWNER, {"script_keys": set(features.KEYS)})
        self.assertTrue(all(new[key]["available"] for key in ("shadow_blocks_fix", "layer_mips_off_thread", "async_compute")))
        self.assertTrue(features.availability(EVERY, OWNER)["shadow_blocks_fix"]["available"], "not looked at: not refused")


class TwoSharpeningFilters(unittest.TestCase):
    ALL = ["0", "0.2", "0.3", "0.4", "0.5", "0.6", "0.8", "1"]

    def test_the_matching_value_is_offered_not_set(self):
        self.assertIn("RCAS 1 примерно равно NIS 0.4", features.SHARP_NOTE)
        rcas = dict(OWNER, upscaler_sharpener="rcas")
        offer = features.sharp_offer(rcas, self.ALL)
        self.assertEqual((offer["value"], offer["measured"], offer["label"]), ("1", True, "Поставить 1"))
        self.assertIn("мягче", offer["text"])
        self.assertEqual(rcas["sharp"], "0.4", "nothing is changed by asking")
        self.assertEqual({sharp: (features.sharp_offer(dict(rcas, sharp=sharp), self.ALL) or {}).get("value") for sharp in self.ALL},
                         {"0": None, "0.2": "0.5", "0.3": "0.8", "0.4": "1", "0.5": None, "0.6": None, "0.8": None, "1": None})
        self.assertFalse(features.sharp_offer(dict(rcas, sharp="0.3"), self.ALL)["measured"])
        self.assertIn("без отдельного замера", features.sharp_offer(dict(rcas, sharp="0.3"), self.ALL)["text"])
        nis = dict(OWNER, sharp="1")
        back = features.sharp_offer(nis, self.ALL)
        self.assertEqual((back["value"], back["measured"]), ("0.4", True))
        self.assertIn("сильнее", back["text"])
        self.assertEqual(features.sharp_offer(dict(OWNER, sharp="0.8"), self.ALL)["value"], "0.3")
        self.assertIsNone(features.sharp_offer(OWNER, self.ALL), "NIS at 0.4: the measured mode, nothing to offer")
        self.assertIsNone(features.sharp_offer(dict(rcas, sharp="1"), self.ALL))
        # Not where the package does not take the value, and not without DLSS (the filter is DLSS's).
        self.assertIsNone(features.sharp_offer(rcas, ["0", "0.2", "0.3", "0.4", "0.5", "0.6"]))
        self.assertIsNone(features.sharp_offer(dict(rcas, upscaler="fsr"), self.ALL))


class TheLaunchersOwnSet(unittest.TestCase):
    OLD = ("if ($cfg.profile -eq 'metro') {\n            $profileSwitches += 'COGNAC_CITY_DETAIL=1'\n        }\n"
           "'COGNAC_TEXTURE_DETAIL=0'\n")

    def script(self) -> str:
        with open(os.path.join(PACKAGE, "bin", "launch.ps1"), encoding="utf-8") as f:
            return f.read()

    def test_nothing_for_the_shipped_script(self):
        for settings in (OWNER, dict(OWNER, detail="1", reflex="on", fg="4x", frame_warp="1", texture_detail="1",
                                     upscaler_sharpener="rcas")):
            self.assertEqual(features.set_words(settings, EVERY, self.script())[0], [])

    def test_a_script_of_before_the_table(self):
        self.assertTrue(features.forces_city_detail(self.OLD))
        self.assertEqual(features.script_keys(self.OLD), set())
        words, notes = features.set_words(OWNER, (), self.OLD)
        self.assertEqual(words, ["COGNAC_CITY_DETAIL="], "the softness fix reaches an older package too")
        self.assertIn("City Detail", " ".join(notes))
        self.assertEqual(features.set_words(dict(OWNER, detail="1"), (), self.OLD)[0], ["COGNAC_CITY_DETAIL=1"])
        self.assertEqual(features.set_words(dict(OWNER, profile="clear"), (), self.OLD)[0], [])
        asked = dict(OWNER, profile="clear", texture_detail="1", reflex="on", fg="2x", native_math="0",
                     upscaler_sharpener="rcas")
        words, notes = features.set_words(asked, EVERY, self.OLD)
        self.assertEqual(words, ["COGNAC_TEXTURE_DETAIL=1", "COGNAC_CITY_NATIVE_MATH=0", "COGNAC_REFLEX=on"])
        self.assertIn("upscaler_sharpener = rcas", " ".join(notes), "an option line cannot travel by -Set: said")
        self.assertEqual(features.set_words(asked, (), None)[0], ["COGNAC_TEXTURE_DETAIL=1", "COGNAC_CITY_NATIVE_MATH=0"])


if __name__ == "__main__":
    unittest.main()
