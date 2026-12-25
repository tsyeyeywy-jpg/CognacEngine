#!/usr/bin/env python3
"""The profile «RTX 3060 Optimized 1440p» and its Quality RT mode (runtime 1.4.2.4, launcher 1.6.6): their values, their
options files, what a start with them gives the runtime, and tools/slow_frames.py on frames made up for it.

    python -I tests/test_cognac_optimized_profile.py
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
from test_cognac_rt_profile import PACKAGE, InAPackage, options, rt  # noqa: E402

BALANCED, QUALITY = "rtx3060-1440p", "rtx3060-1440p-quality"
# What the title itself sets for a Series X, as the runtime's log of 24 December has it ("the title's own values").
CONSOLE = {
    "object_detail_distance": "1", "grass_lod": "1", "small_cull_threshold": "1", "vehicle_hd_count": "2", "tree_quality": "medium",
    "directional_shadow_quality": "high", "local_shadow_quality": "high", "shadow_soft_shadows": "high",
    "shadow_grass_shadows": "medium", "shadow_particle_shadows": "on", "shadow_long_shadows": "off",
    "rt_directional_shadows": "low", "rt_local_shadows": "low", "rt_dynamic_shadows": "on", "rt_lod_light_shadows": "off",
    "bvh_quality": "high", "lighting_quality": "medium", "global_illumination_quality": "medium",
    "volumetrics_lighting_quality": "medium", "reflection_quality": "low", "mirror_quality": "high", "ssro_sample_count": "2",
    "alpha_transmission": "high", "subsurface_scatter_quality": "medium", "pom_quality": "medium", "particle_quality": "medium",
    "water_lighting_quality": "high", "water_reflection_res_x": "512", "water_reflection_res_y": "256",
    "water_reflection_ssr": "on", "water_simulation_quality": "high", "water_surface_wave_sim_quality": "high",
}


class Profile(InAPackage):
    def test_choosing_either_sets_what_the_script_starts_with(self):
        script = (PACKAGE / "bin/launch.ps1").read_text(encoding="utf-8")
        once = re.search(r"if \(\$RTX3060Optimized\) \{\s*\$once = @\{(.*?)\}", script, re.S).group(1)
        self.assertIn(f"$once.profile = '{QUALITY}'", script)
        for key in (BALANCED, QUALITY):
            values = self.save({"profile": key})["values"]
            for name, value in re.findall(r"([a-z_]+)='([^']*)'", once):
                if name not in ("profile", "neural_scale"):
                    self.assertEqual(values[name], value, name)
            self.assertEqual((values["profile"], values["output"], values["scale"], values["cap"], values["fg"], values["neural"], values["sharp"]),
                             (key, "2560x1440", "0.60", "30", "off", "0", "0.4"))
            self.assertEqual(self.on_disk()["profile"], key)
        self.assertEqual(rt.features.render_size("2560x1440", "0.60"), "1536x864")

    def test_the_start(self):
        for key, name in ((BALANCED, "RTX 3060 Optimized 1440p"), (QUALITY, "RTX 3060 Optimized 1440p — Quality RT")):
            self.save({"profile": key})
            cfg = self.on_disk()
            self.assertEqual(rt.features.preset_file(cfg), f"settings-{key}.ini")
            self.assertTrue((self.root / "tools/presets" / f"settings-{key}.ini").is_file())
            for text, budget in (("card_budget = default", "8192"), ("card_budget = 7168", "7168"), ("", "8192")):
                (self.root / "options.ini").write_text(text, encoding="utf-8")
                self.assertEqual(rt.features.arguments(cfg, str(self.root))[:4], ["--console", "series-x", "--card-budget", budget])
            told = rt.CognacRuntime().describe(self.record)
            self.assertEqual((told["render"], told["output"], told["fps_cap"], told["rays"], told["dlss_preset"]),
                             ([1536, 864], [2560, 1440], 30, True, "K"))
            self.assertEqual(told["profile_name"], f"Cognac: {name}")

    def test_another_card_is_offered_neither(self):
        def offered(name):
            with patch.object(rt, "_ve_context", return_value={"root": str(self.root), "class": None, "vendor": None,
                                                               "script_keys": set(), "adapter": {"name": name}}):
                return {BALANCED, QUALITY} & set(self.save(None)["choices"]["profile"])
        self.assertEqual([len(offered(n)) for n in ("NVIDIA GeForce RTX 3060", "NVIDIA GeForce RTX 4060", None)], [2, 0, 2])

    def test_an_older_runtime_is_offered_neither(self):
        script = self.root / "bin/launch.ps1"
        script.write_text(script.read_text(encoding="utf-8").replace(f"|{BALANCED}|{QUALITY}", ""), encoding="utf-8")
        self.assertFalse({BALANCED, QUALITY} & set(rt._ve_choices(str(self.root))["profile"]))

    def test_nothing_that_is_drawn_is_below_the_console(self):
        made, better = options(f"settings-{BALANCED}.ini"), options(f"settings-{QUALITY}.ini")
        for key, value in CONSOLE.items():
            self.assertEqual(made[key], value, key)
        self.assertEqual({k: (made[k], better[k]) for k in made if made[k] != better.get(k)}, {
            "shadow_long_shadows": ("off", "on"), "rt_directional_shadows": ("low", "high"), "rt_local_shadows": ("low", "medium"),
            "rt_lod_light_shadows": ("off", "on"), "reflection_quality": ("low", "medium"), "ssro_sample_count": ("2", "4")})
        for one in (made, better):
            self.assertEqual((one["texture_quality"], one["texture_streaming_quality"], one["people_texture_limit"]), ("high", "high", "ultra"))
            self.assertEqual(one["neural_rendering"], "off")
            self.assertEqual(one["texture_level_bias"], "0", "the title's own, which DLSS asks for")
            self.assertNotEqual(one.get("ray_tracing"), "off")
            self.assertNotIn("vrs_enabled", one)

    def test_only_heavy_programs_are_compared_on_the_card_in_play(self):
        script = (PACKAGE / "bin/launch.ps1").read_text(encoding="utf-8")
        self.assertRegex(script, r"if \(\$optimized -or \$cityHeld\) \{[^}]*\"COGNAC_AUTO_FORMS=\$\(if \(\$cityHeld\) \{ 'kept' \} else \{ 'heavy' \}\)\"")
        self.assertNotIn("COGNAC_AUTO_FORMS=1'", script)
        self.assertRegex(script, r"'heavy' \}\)\"[^}]*'COGNAC_SUBMIT_STAGES=1'[^}]*'COGNAC_STALL_S=5'\s*\}")
        page = (ROOT / "launcher/cognac/web/js/cognac.js").read_text(encoding="utf-8")
        english = (ROOT / "launcher/cognac/web/js/i18n/en.js").read_text(encoding="utf-8")
        table = re.search(r"const cardProfiles=\[(.*?)\n  \];", page, re.S).group(1)
        for text in re.findall(r'"([^"]*[а-яё][^"]*)"', table, re.I):
            self.assertIn(f'"{text}":', english)


@unittest.skipUnless(os.name == "nt", "Windows PowerShell")
class OneRun(InAPackage):
    """bin/launch.ps1 -RTX3060Optimized up to where it would start the runtime: nothing is started."""

    def start(self, *switches):
        (self.root / "game_scarlett_master.exe").touch()
        script = self.root / "bin/launch.ps1"
        prefix, found, _ = (PACKAGE / "bin/launch.ps1").read_text(encoding="utf-8-sig").partition("    $started = Get-Date")
        self.assertTrue(found)
        self.assertNotIn("& $cognacExe", prefix)
        script.write_text(prefix + """
    $all = @{}; Get-ChildItem env: | Where-Object { $_.Name -like 'COGNAC_*' } | ForEach-Object { $all[$_.Name] = $_.Value }
    $all.card = $opt.card_budget; $all.console = [string][bool]$SeriesS
    Write-Output ('probe=' + ($all | ConvertTo-Json -Compress))
} finally { $runtimeLock.Dispose() }
""", encoding="utf-8-sig")
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith(("COGNAC_", "VICTORIA_", "LARP_"))}
        return subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(script), "-GameDirectory",
                               str(self.root), *switches], cwd=self.root, capture_output=True, timeout=60, env=env, errors="replace")

    def test_the_two_modes_for_one_run(self):
        before = (self.root / "cognac-settings.json").read_bytes()
        for mode, key in (("Balanced", BALANCED), ("QualityRT", QUALITY)):
            done = self.start("-RTX3060Optimized", mode)
            self.assertEqual(done.returncode, 0, done.stderr)
            got = json.loads(done.stdout.split("probe=")[-1])
            for name, value in {
                "PROFILE_NAME": key, "RESOLUTION": "2560x1440", "UPSCALER": "dlss", "UPSCALER_SCALE": "0.60", "DLSS_PRESET": "K",
                "NEURAL_RENDERING": "0", "FRAME_GENERATION": "off", "FRAME_WARP": "0", "FRAME_RATE": "30", "EVEN_PACING": "1",
                "ANISOTROPY": "16x", "TEXTURE_DETAIL": "0", "REFLEX": "boost", "SHARPENING": "0.4", "SUBMIT_STAGES": "1", "DRIVER_CACHE_WATCH": "0",
                "AUTO_FORMS": "heavy", "STALL_S": "5", "FRAME_GENERATOR": "fsr", "CITY_FRAMES": "0",
            }.items():
                self.assertEqual(got.get("COGNAC_" + name), value, name)
            self.assertEqual((got["card"], got["console"]), ("8192", "False"))
            self.assertFalse({"COGNAC_CARD_TIMES", "COGNAC_FAST_READS", "COGNAC_NUMBERS_ONCE", "COGNAC_TUNED"} & set(got))
            self.assertEqual((self.root / "data/7952987A/settings-ab.ini").read_bytes(),
                             (PACKAGE / "tools/presets" / f"settings-{key}.ini").read_bytes())
        self.assertEqual((self.root / "cognac-settings.json").read_bytes(), before, "one run only")

    def test_a_switch_of_the_start_wins_and_a_contradiction_stops_it(self):
        got = json.loads(self.start("-RTX3060Optimized", "Balanced", "-Set", "COGNAC_AUTO_FORMS=0").stdout.split("probe=")[-1])
        self.assertEqual(got["COGNAC_AUTO_FORMS"], "0")
        self.assertNotEqual(self.start("-RTX3060Optimized", "Balanced", "-SeriesS").returncode, 0)
        self.assertNotEqual(self.start("-RTX3060Optimized", "Other").returncode, 0)


def tool():
    spec = importlib.util.spec_from_file_location("slow_frames", PACKAGE / "tools/slow_frames.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class SlowFrames(unittest.TestCase):
    HEAD = ("frame,t_us,interval_us,draws,pipeline_wait_us,pipelines_in_play,prep_us,gpu_wait_us,dropped,translated,present_us,"
            "faults,remapped,title_wait_us,pc_made_kb,guard_faults,layer_big_kb,title_commit_kb,title_heap_kb,first_binds")

    def run_of(self, special, log="", usual=30.0):
        temp = tempfile.TemporaryDirectory(prefix="cognac frames ")
        self.addCleanup(temp.cleanup)
        folder, t, rows = Path(temp.name), 0.0, [self.HEAD]
        for n in range(400):
            f = {"ms": usual, "draws": 3000, "faults": 500, "prep_us": 3000, "present_us": 300, **special.get(n, {})}
            t += f["ms"] * 1000
            get = lambda key: str(int(f.get(key, 0)))
            rows.append(",".join([str(n), str(int(t)), str(int(f["ms"] * 1000)), *(get(k) for k in self.HEAD.split(",")[3:])]))
        (folder / "frames.csv").write_text("\n".join(rows) + "\n", encoding="utf-8")
        (folder / "play.log").write_text(log, encoding="utf-8")
        return tool().analyse(folder)

    def test_a_spike_is_named_only_where_its_own_frame_explains_it(self):
        run = self.run_of({
            50: {"ms": 130, "pipeline_wait_us": 95_000}, 100: {"ms": 130, "pipeline_wait_us": 95_000, "translated": 2},
            150: {"ms": 120, "faults": 30_000}, 200: {"ms": 120, "faults": 30_000, "pc_made_kb": 65_536},
            250: {"ms": 90, "gpu_wait_us": 55_000}, 300: {"ms": 90, "present_us": 50_000}, 350: {"ms": 300, "faults": 5_000}})
        self.assertEqual([(f["frame"], f["cause"]) for f in run["slow"]], [
            (50, "PIPELINE_COMPILATION"), (100, "SHADER_TRANSLATION"), (150, "PAGE_FAULT"), (200, "HEAP_ALLOCATION"),
            (250, "GPU_WAIT"), (300, "PRESENT_WAIT"), (350, "UNKNOWN")])
        self.assertEqual(run["over"][100], 5)

    def test_a_stop_of_seconds_is_said_though_the_figures_leave_it_out(self):
        run = self.run_of({200: {"ms": 16_700, "title_wait_us": 16_600_000, "faults": 844}})
        self.assertAlmostEqual(run["figures"]["средний кадр, мс"], 30, places=1)
        text = "\n".join(tool().report(run, 0))
        self.assertIn("Остановки дольше секунды: 1.** В таблицах их нет; вместе с ними средний FPS 14.0.", text)
        self.assertRegex(text, r"\| 200 \| [\d.]+ \| 16\.7 \| 16\.6 \| 844 \|")
        self.assertNotIn("Остановки", "\n".join(tool().report(self.run_of({}), 0)))

    def test_a_heavy_stretch_is_the_scene_and_not_spikes(self):
        head = ("2026-12-24T10:00:00.000000Z  WARN larp_gpu::stall: stall: a hitch: no frame begun for 1000 ms (frame 0; "
                "COGNAC_HITCH_MS); nothing\n")
        # The present of frame 0 is at 0.06 s of the frames' clock, the line a second later.
        state = "2026-12-24T10:00:20.000000Z  INFO x: state now: fps=16.0 vram_mb=7000 vram_budget_mb=11345 gpu_held={} limit=gpu\n"
        for held, said in (("no", "GPU_WAIT"), ("power-limit", "GPU_WAIT"), ("temperature-limit", "GPU_WAIT, карта сбрасывает частоту от нагрева")):
            run = self.run_of({}, head + state.format(held), usual=60.0)
            self.assertFalse(run["spikes"])
            self.assertEqual(run["scenes"][said], sum(run["scenes"].values()) - run["scenes"]["нет данных о сцене (лог до 1.4.2.1)"], held)
            self.assertGreater(run["scenes"][said], 250)

    def test_what_the_card_chose_is_added_up(self):
        line = ("2026-12-24T10:00:0{}.000000Z  INFO larp_gpu::pipeline::forms: program forms: {} program={} form=\"{}\" "
                "ms_before={} ms_with={} frames=90 / 91\n")
        won, lost = "the new form is faster and stays", "the form in use stays"
        run = self.run_of({}, line.format(1, won, "a53a7977fe762268", "own-lanes", "6.600", "1.500")
                          + line.format(2, won, "a53a7977fe762268", "own-lanes-skips", "1.500", "1.250")
                          + line.format(3, lost, "5cf00dc39042edaf", "skips", "1.300", "1.290"))
        text = "\n".join(tool().report(run, 0))
        self.assertIn("сравнила 3, быстрее оказались 2, вместе 5.35 мс на кадр", text)
        self.assertIn("| a53a7977fe762268 | own-lanes-skips | 1.500 | 1.250 |", text)
        self.assertNotIn("5cf00dc39042edaf", text)
        self.assertNotIn("Формы программ", "\n".join(tool().report(self.run_of({}), 0)))

    CHAINED = HEAD + (",tick_at_us,built_at_us,tick_end_at_us,posted_at_us,origin_at_us,first_send_at_us,last_send_at_us,"
                      "cap_wait_us,tick_sleep_us,dry_sends")

    def chained(self, special, log=""):
        """Frames of 30 ms: built 2, posted 3, begun 4, sent from 9 to 25 ms after the present before, moved by `special`."""
        temp = tempfile.TemporaryDirectory(prefix="cognac chain ")
        self.addCleanup(temp.cleanup)
        folder, t, rows = Path(temp.name), 0, [self.CHAINED]
        for n in range(400):
            f = {"ms": 30, "built": 2, "posted": 3, "origin": 4, "first": 9, "last": 25, "cap": 0, "dry": 0, **special.get(n, {})}
            at = {key: t + f[key] * 1000 for key in ("built", "posted", "origin", "first", "last")}
            t += f["ms"] * 1000
            rows.append(",".join(map(str, [n, t, f["ms"] * 1000, 3000, *[0] * 16, max(at["built"] - 1000, 0), at["built"], at["built"] + 500,
                                           at["posted"], at["origin"], at["first"], at["last"], f["cap"] * 1000, 0, f["dry"]])))
        (folder / "frames.csv").write_text("\n".join(rows) + "\n", encoding="utf-8")
        (folder / "play.log").write_text(log, encoding="utf-8")
        return tool().analyse(folder)

    def test_a_spike_nothing_explains_is_laid_to_the_thread_that_was_late(self):
        late = lambda **moved: {"ms": 130, "last": 125, **moved}
        run = self.chained({
            50: late(built=102, posted=103, origin=104, first=109),     # the update thread handed the frame over late
            100: late(built=2, posted=103, origin=104, first=109),      # the render thread began it late
            150: late(),                                                # its sending took long
            200: late(built=102, posted=103, origin=104, first=109, cap=100)})      # the cap held it: not a thread
        self.assertEqual([(f["frame"], f["cause"]) for f in run["slow"]],
                         [(50, "TITLE_UPDATE"), (100, "TITLE_RENDER"), (150, "SUBMISSION"), (200, "UNKNOWN")])

    def test_the_way_of_a_frame_adds_up_to_it(self):
        run = self.chained({n: {"dry": 1} for n in range(0, 400, 2)})
        self.assertEqual(tool().stages(run["frames"][10]), [4, 0, 5, 16, 5])
        text = "\n".join(tool().report(run, 0))
        self.assertIn("| обычная, 2000-3500 | 400 | 4.0 | 0.0 | 5.0 | 16.0 | 5.0 | 100% | 100% | 50% | 1.0 | 0.5 |", text)
        self.assertNotIn("Путь кадра", "\n".join(tool().report(self.run_of({}), 0)), "an older run has none")

    def test_the_threads_and_the_history_of_dlss(self):
        head = ("2026-12-24T10:00:00.000000Z  WARN larp_gpu::stall: stall: a hitch: no frame begun for 1000 ms (frame 0; "
                "COGNAC_HITCH_MS); nothing\n")
        both = ("2026-12-24T10:00:0{0}.000000Z  INFO x: state now: fps=16.0 dlss_runs=100 dlss_resets={1} limit=cpu\n"
                "2026-12-24T10:00:0{0}.000100Z  INFO x: threads now, ms of a processor a frame: title-render {2}, #4711 9.0; all 140 "
                "together 6.0 processors\n")
        text = "\n".join(tool().report(self.chained({}, head + both.format(3, 0, 20.0) + both.format(8, 2, 30.0)), 0))
        self.assertIn("title-render 25.0, #4711 9.0; все вместе 6.0 ядра", text)
        self.assertIn("DLSS: 200 проходов, из них без истории прошлых кадров 2 (1.0%).", text)

    def test_the_figures(self):
        run = self.run_of({n: {"ms": 60} for n in range(0, 400, 4)})
        self.assertEqual(run["figures"]["медиана, мс"], 30)
        self.assertAlmostEqual(run["figures"]["средний кадр, мс"], 37.5, places=1)
        self.assertEqual(run["beat"][0], 4, "every fourth frame")
        text = "\n".join(tool().report(run, 5))
        self.assertIn("каждый 4-й кадр", text)
        self.assertIn("| средний кадр, мс | ≤ 33.34 | 37.5 | нет |", text)


if __name__ == "__main__":
    unittest.main()
