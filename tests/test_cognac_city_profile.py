#!/usr/bin/env python3
"""The profiles «RTX 3060 — City ...» (five of runtime 1.4.2.5, Stable 25 of 1.4.2.8): the launcher, bin/launch.ps1 -City and the options files
say the same of each, what a start gives the runtime, and tools/city_report.py on frames made up for it.

    python -I tests/test_cognac_city_profile.py
"""
import importlib.util
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tests"))
from test_cognac_optimized_profile import OneRun, SlowFrames  # noqa: E402
from test_cognac_rt_profile import PACKAGE, InAPackage, options, rt  # noqa: E402

# key: (-City, scale, render size, cap, sharpness, filtering, frame generation, rays)
CITY = {
    "city-stable-20": ("Stable20", "0.60", "1536x864", "20", "0.4", "16x", "off", True),
    "city-quality": ("Quality", "0.667", "1712x960", "25", "0.3", "16x", "off", True),
    "city-performance": ("Performance", "0.5", "1280x720", "30", "0.4", "8x", "off", False),
    "city-smooth-40": ("Smooth40", "0.5", "1280x720", "20", "0.4", "16x", "2x", False),
    "city-smooth-60": ("Smooth60", "0.5", "1280x720", "20", "0.4", "16x", "3x", False),
    "city-stable-25": ("Stable25", "0.60", "1536x864", "25", "0.5", "16x", "off", True),
}
# Those that trace the reflections alone, the sun's shadows from the map.
REFLECTIONS = ("city-stable-20", "city-stable-25")
SCALE = {"0.60": "0.6", "0.667": "quality", "0.5": "performance"}


class Profile(InAPackage):
    def test_the_launcher_and_the_options_file_agree(self):
        self.assertEqual(tuple(CITY), rt.features.CITY)
        for key, (_, scale, size, cap, sharp, af, fg, rays) in CITY.items():
            values = self.save({"profile": key})["values"]
            self.assertEqual([values[k] for k in ("profile", "console", "output", "scale", "cap", "sharp", "af", "fg", "upscaler", "pacing", "mips")],
                             [key, "series-x", "2560x1440", scale, cap, sharp, af, fg, "dlss", "1", "1024"], key)
            self.assertEqual(rt.features.render_size("2560x1440", scale), size)
            made = options(f"settings-{key}.ini")
            self.assertEqual([made[k] for k in ("frame_rate", "upscaler_mode", "upscaler_sharpening", "anisotropy", "frame_generation")],
                             [cap, SCALE[scale], sharp, af, fg], key)
            self.assertEqual(made["ray_tracing"], "reflections" if key in REFLECTIONS else "on" if rays else "off")
            self.assertEqual(made["frame_generator"], "mvfg" if fg == "3x" else "fsr")
            self.assertEqual((made["texture_quality"], made["texture_streaming_quality"], made["texture_level_bias"], made["neural_rendering"]),
                             ("high", "high", "0", "off"), key)
            self.assertEqual(values["reflex"], "on" if key == "city-stable-25" else "boost", key)
            self.assertEqual(made["reflex"], values["reflex"], key)
            self.assertEqual({k: v for k, v in made.items() if k.startswith("water_")}, {
                "water_lighting_quality": "high", "water_reflection_res_x": "512", "water_reflection_res_y": "256",
                "water_reflection_ssr": "on", "water_simulation_quality": "high", "water_surface_wave_sim_quality": "high"}, key)

    def test_the_start_leaves_the_cards_budget_to_the_runtime(self):
        for key, (_, _, size, cap, _, _, _, rays) in CITY.items():
            self.save({"profile": key})
            cfg = self.on_disk()
            for text, budget in (("card_budget = default", []), ("card_budget = 7168", ["--card-budget", "7168"])):
                (self.root / "options.ini").write_text(text, encoding="utf-8")
                self.assertEqual(rt.features.arguments(cfg, str(self.root)), ["--console", "series-x", *budget, "--", "-skipToIIS"])
            told = rt.CognacRuntime().describe(self.record)
            self.assertEqual((told["render"], told["fps_cap"], told["rays"]), ([int(n) for n in size.split("x")], int(cap), rays), key)
            self.assertTrue(told["profile_name"].startswith("Cognac: RTX 3060 — City "), told["profile_name"])

    def test_another_card_and_an_older_runtime_are_offered_none(self):
        def offered(name):
            with patch.object(rt, "_ve_context", return_value={"root": str(self.root), "class": None, "vendor": None,
                                                               "script_keys": set(), "adapter": {"name": name}}):
                return len(set(CITY) & set(self.save(None)["choices"]["profile"]))
        self.assertEqual([offered(n) for n in ("NVIDIA GeForce RTX 3060", "NVIDIA GeForce RTX 4060", None)], [6, 0, 6])
        script = self.root / "bin/launch.ps1"
        script.write_text(script.read_text(encoding="utf-8").replace("|" + "|".join(CITY), "").replace("cap='20|25|30|40|60|120|240'", "cap='25|30|40|60|120'"),
                          encoding="utf-8")
        choices = rt._ve_choices(str(self.root))
        self.assertFalse(set(CITY) & set(choices["profile"]))
        self.assertEqual(choices["cap"], ["25", "30", "40", "60", "120"])

    def test_the_page_names_them_and_says_what_no_limit_is(self):
        page = (ROOT / "launcher/cognac/web/js/cognac.js").read_text(encoding="utf-8")
        english = (ROOT / "launcher/cognac/web/js/i18n/en.js").read_text(encoding="utf-8")
        for key in CITY:
            self.assertIn(f'"{key}":"{rt._ve_profile_name(key)}"', page)
            self.assertIn(f'["{key}",', page)
        self.assertIn('"Без ограничения": "No limit"', english)


@unittest.skipUnless(os.name == "nt", "Windows PowerShell")
class City(OneRun):
    test_the_two_modes_for_one_run = test_a_switch_of_the_start_wins_and_a_contradiction_stops_it = None

    def test_each_for_one_run(self):
        before = (self.root / "cognac-settings.json").read_bytes()
        for key, (name, scale, _, cap, sharp, af, fg, _) in CITY.items():
            done = self.start("-City", name)
            self.assertEqual(done.returncode, 0, done.stderr)
            got = json.loads(done.stdout.split("probe=")[-1])
            for var, value in {
                "PROFILE_NAME": key, "RESOLUTION": "2560x1440", "UPSCALER": "dlss", "UPSCALER_SCALE": scale, "FRAME_RATE": cap,
                "SHARPENING": sharp, "ANISOTROPY": af, "FRAME_GENERATION": fg, "FRAME_GENERATOR": "mvfg" if fg == "3x" else "fsr",
                "FRAME_WARP": "0", "NEURAL_RENDERING": "0", "EVEN_PACING": "1", "KEPT_MIPS_MB": "1024",
                "REFLEX": "on" if key == "city-stable-25" else "boost",
                "AUTO_FORMS": "kept", "DLSS_PRESET": "M", "DRIVER_CACHE_WATCH": "0", "PIPELINE_CAP": "1", "TEXTURE_DETAIL": "0",
                # F10 can start DLSS 5 in the running game (1.4.2.6), at the size the launcher has.
                "NEURAL_SCALE": "25",
            }.items():
                self.assertEqual(got.get("COGNAC_" + var), value, f"{key}: {var}")
            self.assertTrue(got["COGNAC_CPU_SAMPLES"].endswith("logs\\samples.txt"), key)
            self.assertNotIn("COGNAC_CPU_SAMPLES_SHARE", got)
            self.assertEqual((got["card"], got["console"]), ("default", "False"))
            self.assertEqual((self.root / "data/7952987A/settings-ab.ini").read_bytes(),
                             (PACKAGE / "tools/presets" / f"settings-{key}.ini").read_bytes())
        neural = json.loads(self.start("-City", "Stable25", "-DLSS5").stdout.split("probe=")[-1])
        self.assertEqual((neural["COGNAC_NEURAL_RENDERING"], neural["COGNAC_NEURAL_SCALE"], neural["COGNAC_PROFILE_NAME"]), ("1", "25", "city-stable-25"))
        self.assertEqual((self.root / "cognac-settings.json").read_bytes(), before, "one run only")

    def test_the_dlss_model_picked_in_f10_stays(self):
        kept = self.root / "cognac-settings.json"
        for preset, picked, want in (("K", "", "M"), ("K", "K", "K"), ("M", "K", "M"), ("M", "M", "M"), ("L", "", "M")):
            kept.write_text(json.dumps({**json.loads(kept.read_text(encoding="utf-8-sig")), "preset": preset, "dlss_model": picked}), encoding="utf-8")
            got = json.loads(self.start("-City", "Stable25").stdout.split("probe=")[-1])
            self.assertEqual(got["COGNAC_DLSS_PRESET"], want, (preset, picked))
            self.assertNotIn("COGNAC_DRIVER_THREADS", got, "the runtime's own default: a variable here is another identity of the warm pipelines")

    def test_a_contradiction_stops_it(self):
        self.assertNotEqual(self.start("-City", "Quality", "-RTX3060RT").returncode, 0)
        self.assertNotEqual(self.start("-City", "Other").returncode, 0)
        self.assertNotEqual(self.start("-DLSS5").returncode, 0)

    def test_the_benchmark_only_says_what_it_would_start(self):
        def said(*switches):
            return subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(self.root / "bin/City-Benchmark.ps1"),
                                   *switches, "-WhatIfOnly"], capture_output=True, text=True, timeout=60)
        steps = said("-Compare").stdout.split("\n")
        keys = {line.split()[2] for line in steps if line.startswith("+")}
        self.assertGreater(len(keys), 10)
        # (The runtime's sources are not in a package of the launcher alone.)
        source = ROOT / "runtime-city/crates/larp-game/src/settings.rs"
        source = source.read_text(encoding="utf-8") if source.is_file() else ""
        for key in keys if source else ():
            at = source.index(f'"{key}"')
            when = re.search(r"When::(\w+)", source[at:])
            self.assertEqual(when.group(1), "Now", key)
        self.assertIn("CITY-Stable20-cold", said("-City", "Stable20", "-Pass", "cold").stdout)
        with_model = said("-City", "Stable25", "-DLSS5", "-Pass", "2").stdout
        self.assertIn("CITY-Stable25-DLSS5-2", with_model)
        self.assertRegex(with_model, r"DLSS5\s+True")
        self.assertIn("CITY-Stable25-1", said("-City", "Stable25").stdout)
        pauses = said("-City", "Stable20", "-Find", "pauses").stdout
        self.assertIn("FIND-Stable20-pauses", pauses)  # (not CITY-: what it does costs frames, so no report counts it)
        self.assertIn("COGNAC_HITCH_STACKS=12", pauses)
        self.assertIn("COGNAC_CARD_TIMES=1", said("-Installed", "-Find", "passes").stdout)
        cpu = said("-City", "Stable20", "-Find", "cpu").stdout
        self.assertIn("FIND-Stable20-cpu", cpu)
        self.assertIn("COGNAC_CPU_SAMPLES_SHARE=100", cpu)
        self.assertNotEqual(said("-City", "Quality", "-Find", "passes", "-ForCompare").returncode, 0)
        self.assertFalse((self.root / "logs/city-live.txt").exists())


def tool():
    sys.path.insert(0, str(PACKAGE / "tools"))
    spec = importlib.util.spec_from_file_location("city_report", PACKAGE / "tools/city_report.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class Report(unittest.TestCase):
    def folder(self, ms, log="", draws=9000, label="", state=None):
        temp = tempfile.TemporaryDirectory(prefix="cognac city ", suffix=label)
        self.addCleanup(temp.cleanup)
        head = SlowFrames.HEAD + (",card_idle_us,vram_mb,vram_budget_mb,ram_mb,step" if state else "")
        t, rows = 0.0, [head]
        for n, one in enumerate(ms):
            t += one * 1000
            rows.append(",".join([str(n), str(int(t)), str(int(one * 1000)), str(draws), *["0"] * (len(SlowFrames.HEAD.split(",")) - 4),
                                  *(map(str, state(n)) if state else ())]))
        (Path(temp.name) / "frames.csv").write_text("\n".join(rows) + "\n", encoding="utf-8")
        (Path(temp.name) / "play.log").write_text(log, encoding="utf-8")
        return temp.name

    def test_the_goals_are_judged_and_menus_do_not_count(self):
        t = tool()
        good, bad = self.folder([50.0] * 400), self.folder([50.0] * 300 + [85.0] * 60 + [120.0] * 3)
        text = "\n".join(t.report([good, bad, self.folder([16.0] * 400, draws=300)], None, None, t.CITY_DRAWS))
        self.assertEqual(text.count("цели 20 FPS выполнены"), 1)
        self.assertIn("нет: P95 85 > 55, P99 85 > 65", text)
        self.assertIn("мало кадров", text)
        self.assertEqual((t.figures(t.drive(bad))[">80 мс"], t.figures(t.drive(bad))[">100 мс"]), (63, 3))

    def test_stable_25_has_goals_of_its_own_and_the_frames_say_what_the_card_took(self):
        t = tool()
        state = lambda n: (4000, 8000 + n // 10, 9400, 17000, 0 if n < 200 else 3)
        even = self.folder([40.0] * 390 + [48.0] * 10, label="_CITY-Stable25-1", state=state)
        text = "\n".join(t.report([even, self.folder([42.0] * 400, label="_CITY-Stable25-2")], None, None, t.CITY_DRAWS))
        self.assertEqual(text.count("цели 25 FPS выполнены"), 1)
        self.assertIn("нет: P50 42 > 41.67", text)
        self.assertRegex(text, r"\| 36\.2 \| 36\.0 \| 36\.0 \| 8039 из 9400 \| \+10 \| 17000 \| \+0 \| 0: 50 %, 3: 50 % \|")
        fig = t.figures(t.drive(even))
        self.assertAlmostEqual(fig["1% low"], 1000 / 48)
        self.assertEqual([fig[f">{limit} мс"] for limit in (50, 60, 80, 100)], [0, 0, 0, 0])
        # A file of an older version has no such columns: nothing is made up for it.
        self.assertIsNone(t.beside(t.drive(self.folder([50.0] * 200))))

    def test_what_held_the_frame_is_said_from_the_log(self):
        state = "2026 INFO x: state now: render=1536x864 draws={} gpu_ms={} cpu_ms=50.0 gpu_others_ms=4.0 gpu_mhz=1800 gpu_held={}"
        log = [state.format(9000, 54.0, "no"), state.format(9000, 56.0, "temperature-limit"), state.format(300, 9.0, "no"),
               "2026 INFO x: quality: the city profile's step from=2 to=3 mean_ms=61.0", "2026 INFO x: quality: the city profile's step from=3 to=2 mean_ms=40.0",
               "2026 INFO x: driver threads: compared 8 times over a drive: kept on one core"]
        t = tool()
        text = "\n".join(t.report([self.folder([60.0] * 400, "\n".join(log)), self.folder([60.0] * 400)], None, None, t.CITY_DRAWS))
        self.assertRegex(text, r"\| 55\.0 \| 50\.0 \| 4\.0 \| 1800 \| 50 % \| 3 \|")
        self.assertIn("потоки драйвера: compared 8 times", text)
        self.assertEqual(text.count("temperature"), 0)
        # A log of an older version has less in it, and a run without a log none.
        old = "\n".join(t.why([self.folder([60.0], "x state now: draws=5000 gpu_ms=50.0 cpu_ms=unknown")]))
        self.assertRegex(old, r"\| 50\.0 \| нет данных \| нет данных \| нет данных \| 0 % \| – \|")

    def test_what_an_option_costs_is_said_turn_by_turn(self):
        ms, log, at = [], [], 0
        for turn in range(3):
            for key, value, cost in (("ray_tracing", "on", 8), ("ray_tracing", "off", 0)):
                log.append(f"2026 INFO x: input script: frame {at}, {at / 20:.1f} s: set {key} {value}")
                ms += [60.0 + cost + turn] * 60
                at += 60
        for turn in range(3):
            for value in ("1", "4"):
                log.append(f"2026 INFO x: input script: frame {at}, 1.0 s: set small_cull_threshold {value}")
                ms += [60.0 + (turn % 2) * (1 if value == "1" else -1)] * 60
                at += 60
        log.append(f"2026 INFO x: input script: frame {at}, 1.0 s: set small_cull_threshold default")
        text = "\n".join(tool().options(self.folder(ms + [60.0], "\n".join(log))))
        self.assertRegex(text, r"\| ray_tracing \| on \| off \| 69\.0 \| 61\.0 \| \+8\.0 \| 0\.0 \| 3 \| дороже: on \|")
        self.assertRegex(text, r"\| small_cull_threshold \|.*меньше разброса \|")


if __name__ == "__main__":
    unittest.main()
