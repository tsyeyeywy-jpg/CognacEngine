#!/usr/bin/env python3
"""The profile «RTX 3060 — 1440p RT» (runtime 1.4.2.1, launcher 1.6.5): its values, its options file, what a start with
it gives the runtime, and the measured figures the first page shows.

    python -I tests/test_cognac_rt_profile.py
"""
import configparser
import json
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "runtime-city" / "package"
sys.path.insert(0, str(ROOT / "launcher" / "cognac"))
sys.path.insert(0, str(ROOT / "launcher" / "cognac" / "backend"))
sys.path.insert(0, str(ROOT / "tests"))
from test_city_features import rt  # noqa: E402  (the backend, loaded as the other package tests load it)

KEY = "rtx3060-1440p-rt"
STATE = ("2026-12-24T09:4{n}:00.000001Z  INFO larp_gpu::overlay::monitor::stateline: state now: render=1536x864 "
         "output=2560x1440 upscaler=dlss rays={rays} neural=on neural_runs=31 fps={fps} draws={draws} frame_ms={ms} "
         "gpu_ms={gpu} cpu_ms=21.5 vram_mb={vram} vram_budget_mb=11345 ram_mb=14020 commit_mb=20110 faults_s=1800 "
         "limit={limit}\n")


def options(name):
    cfg = configparser.ConfigParser()
    cfg.read(PACKAGE / "tools/presets" / name, encoding="utf-8")
    return {**cfg["picture"], **cfg["untested"]}


class InAPackage(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="cognac rt ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "package"
        shutil.copytree(PACKAGE, self.root)
        (self.root / "logs").mkdir(exist_ok=True)
        self.ctx = SimpleNamespace(game_dir=lambda: str(self.root), can_run=False, isolated=True)
        self.record = {"path": str(self.root), "adapter": "cognac-package"}

    def save(self, patch_):
        with patch.object(rt, "active", return_value=self.record):
            return rt._ve_settings(self.ctx, patch_, force=True)

    def on_disk(self):
        return json.loads((self.root / "cognac-settings.json").read_text(encoding="utf-8"))


class Profile(InAPackage):
    def test_choosing_it_sets_what_the_script_starts_with(self):
        values = self.save({"profile": KEY})["values"]
        script = (PACKAGE / "bin/launch.ps1").read_text(encoding="utf-8")
        once = re.search(r"if \(\$RTX3060RT\) \{\s*\$once = @\{(.*?)\}", script, re.S).group(1)
        for key, value in re.findall(r"([a-z_]+)='([^']*)'", once):
            if key in ("neural", "neural_scale"):
                continue        # a switch of a component: on only where the model and a GeForce RTX are there
            self.assertEqual(values[key], value, key)
        self.assertEqual((values["output"], values["scale"], values["cap"], values["fg"]), ("2560x1440", "0.60", "25", "off"))
        self.assertEqual(rt.features.render_size("2560x1440", "0.60"), "1536x864")
        self.assertEqual(self.on_disk()["scale"], "0.60")

    def test_neural_rendering_comes_with_it_where_the_card_has_it(self):
        with patch.object(rt, "_ve_optional_values", side_effect=lambda declared, context, key: list(rt.features.ROWS[key]["values"])), \
                patch.object(rt.features, "problems", return_value=[]):
            self.assertEqual(self.save({"profile": KEY})["values"]["neural"], "1")
        with patch.object(rt, "_ve_optional_values", return_value=[]):
            self.save({"profile": "clear"})
            self.save({"neural": "0"})
            self.assertEqual(self.save({"profile": KEY})["values"]["neural"], "0")

    def test_the_start(self):
        self.save({"profile": KEY})
        cfg = self.on_disk()
        self.assertEqual(rt.features.preset_file(cfg), f"settings-{KEY}.ini")
        for text, budget in (("card_budget = default", "6144"), ("card_budget = 7168", "7168"), ("card_budget = 9216", "8192"), ("", "6144")):
            (self.root / "options.ini").write_text(text, encoding="utf-8")
            args = rt.features.arguments(cfg, str(self.root))
            self.assertEqual(args[:4], ["--console", "series-x", "--card-budget", budget], text)
        told = rt.CognacRuntime().describe(self.record)
        self.assertEqual((told["render"], told["output"], told["render_scale"], told["fps_cap"], told["rays"], told["dlss_preset"]),
                         ([1536, 864], [2560, 1440], 0.6, 25, True, "K"))
        self.assertEqual(told["profile_name"], "Cognac: RTX 3060 — 1440p RT")
        self.assertNotIn("гарант", json.dumps(told, ensure_ascii=False).lower())

    def test_an_older_runtime_is_offered_neither_the_profile_nor_the_scale(self):
        script = self.root / "bin/launch.ps1"
        script.write_text(script.read_text(encoding="utf-8").replace("|" + KEY, "").replace("0.60|", ""), encoding="utf-8")
        choices = rt._ve_choices(str(self.root))
        self.assertNotIn(KEY, choices["profile"])
        self.assertNotIn("0.60", choices["scale"])
        self.assertNotIn("0.60", rt.features.base_choices(rt._VE_ALLOWED, None)["scale"])

    def test_another_card_is_not_offered_a_profile_named_after_this_one(self):
        def offered(name):
            with patch.object(rt, "_ve_context", return_value={"root": str(self.root), "class": None, "vendor": None,
                                                               "script_keys": set(), "adapter": {"name": name}}):
                return KEY in self.save(None)["choices"]["profile"]
        self.assertEqual([offered(n) for n in ("NVIDIA GeForce RTX 3060", "NVIDIA GeForce RTX 4060", None)], [True, False, True])

    def test_a_goal_still_steps_between_the_known_scales(self):
        machine = rt._machine()
        self.assertEqual(tuple(rt._VE_ALLOWED["scale"]), machine.SCALES)
        self.assertNotIn("0.60", machine.GOAL_SCALES)

    def test_the_options_file_keeps_what_must_not_be_cut(self):
        made, base = options(f"settings-{KEY}.ini"), options("settings-1440p-quality.ini")
        # How far and how much is drawn, every shadow, the light, the water and the faces: as in 1440p Quality.
        for key in ("object_detail_distance", "grass_lod", "small_cull_threshold", "vehicle_hd_count", "tree_quality",
                    "shadow_long_shadows", "shadow_particle_shadows", "rt_lod_light_shadows", "rt_dynamic_shadows",
                    "rt_directional_shadows", "directional_shadow_quality", "local_shadow_quality", "shadow_soft_shadows",
                    "lighting_quality", "global_illumination_quality", "mirror_quality", "subsurface_scatter_quality",
                    "people_texture_limit", "vehicle_texture_limit", "texture_quality", "texture_streaming_quality",
                    "water_lighting_quality", "water_reflection_res_x", "water_reflection_res_y", "water_reflection_ssr",
                    "water_simulation_quality", "water_surface_wave_sim_quality"):
            self.assertEqual(made[key], base[key], key)
        self.assertEqual((made["ray_tracing"], made["neural_rendering"]), ("on", "on"))
        self.assertEqual({k for k in base if made.get(k) != base[k]},
                         {"reflex", "texture_distance_high_mat", "texture_distance_medium_mat", "texture_distance_buildings",
                          "texture_distance_objects", "shadow_grass_shadows", "rt_local_shadows", "volumetrics_lighting_quality",
                          "reflection_quality", "ssro_sample_count", "pom_quality", "particle_quality"})
        self.assertFalse([k for k in base if made[k] == "off" and base[k] != "off"])

    def test_rays_off_in_an_options_file_is_said(self):
        path = self.root / "tools/presets" / f"settings-{KEY}.ini"
        cfg = {"profile": KEY, "console": "series-x"}
        self.assertTrue(rt.features.preset_rays(cfg, str(self.root)))
        path.write_text(path.read_text(encoding="utf-8").replace("ray_tracing = on", "ray_tracing = off"), encoding="utf-8")
        self.assertFalse(rt.features.preset_rays(cfg, str(self.root)))
        path.unlink()
        self.assertIsNone(rt.features.preset_rays(cfg, str(self.root)))


class Measured(InAPackage):
    def frame(self, text):
        (self.root / "logs/play.log").write_text(text, encoding="utf-8")
        with patch.object(rt, "active", return_value=self.record):
            return rt.frame_state(self.ctx)

    def test_the_runtimes_own_line(self):
        rows = [(24.0, 3000, 41.7, 40.0, 6100, "gpu"), (20.0, 5000, 50.0, 48.0, 6300, "gpu"), (25.0, 2800, 40.0, 33.0, 6200, "cap"),
                (60.0, 14, 16.7, 1.0, 1500, "cap")]
        text = "".join(STATE.format(n=i, rays="on", fps=f, draws=d, ms=m, gpu=g, vram=v, limit=l) for i, (f, d, m, g, v, l) in enumerate(rows))
        got = self.frame(text)
        self.assertEqual((got["live"], got["reports"], got["now"]["draws"]), (False, 3, 14.0))
        scene = got["scene"]
        self.assertEqual((scene["frame_ms"], scene["gpu_ms"], scene["cpu_ms"], scene["vram_mb"], scene["vram_peak_mb"]), (41.7, 40.0, 21.5, 6200.0, 6300.0))
        self.assertEqual((scene["render"], scene["output"], scene["rays"], scene["neural"], scene["limit"]), ([1536, 864], [2560, 1440], True, "on", "gpu"))
        self.assertEqual(scene["fps"], 22.8)        # three stretches of 41.7, 50 and 40 ms, not the middle one's
        self.assertEqual(got["estimate_gb"], 7.5)

    def test_now_is_said_only_of_now(self):
        line = STATE.format(n=0, rays="off", fps=24.0, draws=3000, ms=41.7, gpu=40.0, vram=6100, limit="gpu")
        got = self.frame(time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime()) + line[19:])
        self.assertTrue(got["live"])
        self.assertIs(got["now"]["rays"], False)

    def test_what_was_not_measured_is_none(self):
        line = STATE.format(n=0, rays="on", fps=24.0, draws=3000, ms=41.7, gpu="na", vram="na", limit="na")
        got = self.frame(line)
        self.assertEqual((got["now"]["gpu_ms"], got["now"]["vram_mb"], got["now"]["limit"], got["scene"]["limit"]), (None, None, None, None))

    def test_an_older_runtimes_log(self):
        got = self.frame(
            "\x1b[2m2026-12-24T09:44:04.149710Z\x1b[0m  INFO larp_gpu::host: 19.8 fps, 50.0 ms/frame (3.3 ms preparing: copies 0.1 ms 0.2 MB; "
            "5.2 ms on the GPU; 0.1 ms copying back 0.0 MB), 2114 draws/frame; dropped per frame: 0 without a host pipeline (0 being made), "
            "0 indirect executions; the card about 96% busy\n"
            "2026-12-24T09:44:04.149910Z  INFO larp_gpu::host:   card memory, the system's count: the card's own in use 8042 MB of a budget of 11345 MB, x\n")
        now = got["now"]
        self.assertEqual((now["fps"], now["gpu_ms"], now["cpu_ms"], now["vram_mb"], now["rays"], now["limit"]), (19.8, 48.0, None, 8042.0, None, None))

    def test_no_log_and_no_package(self):
        with patch.object(rt, "active", return_value=self.record):
            got = rt.frame_state(self.ctx)
        self.assertEqual((got["active"], got["now"], got["scene"]), (True, None, None))
        with patch.object(rt, "active", return_value=None):
            self.assertEqual(rt.frame_state(self.ctx), {"active": False})


class Report(unittest.TestCase):
    """tools/session_report.py of the package: only frames of the world, and a dash for what was not written."""

    def run_folder(self, root, name, ms, state=True, switches=""):
        folder = root / name
        folder.mkdir()
        rows = ["frame,t_us,interval_us,draws,faults"] + [f"{i},{i},{int(ms * 1000)},3000,100" for i in range(200)]
        rows += [f"{i},{i},16000,14,0" for i in range(300)] + ["9,9,4000"]
        (folder / "frames.csv").write_text("\n".join(rows), encoding="utf-8")
        text = STATE.format(n=0, rays="on", fps=1000 / ms, draws=3000, ms=ms, gpu=ms - 2, vram=6100, limit="gpu") if state else ""
        (folder / "play.log").write_text(text, encoding="utf-8")
        (folder / "run.txt").write_text("label x\nset      " + switches + "\n", encoding="utf-8")
        return folder

    def report(self, *args):
        done = subprocess.run([sys.executable, "-X", "utf8", str(PACKAGE / "tools/session_report.py"), *map(str, args)], capture_output=True, timeout=60)
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout.decode("utf-8")

    def test_before_after_and_the_four_cases(self):
        with tempfile.TemporaryDirectory(prefix="cognac report ") as temp:
            root = Path(temp)
            a = self.run_folder(root, "a", 50, state=False, switches="COGNAC_FRAME_RATE=60")
            b = self.run_folder(root, "b", 40, switches="COGNAC_FRAME_RATE=25")
            text = self.report(a, b)
            self.assertIn("| Медиана времени кадра | 50,0 мс | 40,0 мс | -10,0 мс (-20 %) |", text)
            self.assertIn("| GPU frametime | — | 38,0 мс | — |", text)
            self.assertIn("FRAME_RATE: 60 → 25", text)
            for case, ms in zip("ABCD", (60, 52, 45, 40)):
                self.run_folder(root, f"2026-12-24_12-00-00_RTNR-{case}", ms)
            text = self.report("--rtnr", root)
            self.assertIn("| Трассировка (тени от солнца и отражения), с NR | +15,0 мс | +15,0 мс |", text)
            self.assertIn("| Neural Rendering, без трассировки | +5,0 мс | +5,0 мс |", text)


if __name__ == "__main__":
    unittest.main()
