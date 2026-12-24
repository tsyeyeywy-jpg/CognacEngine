#!/usr/bin/env python3
"""tools/compare_ab.py: two runtimes on the same route, from made-up sessions in the temp folder.

    python -I tests/test_cognac_compare_ab.py

No game: the "runtimes" of the driving test are folders whose bin\\launch.ps1 writes a small session and ends.
"""
from __future__ import annotations

import csv
import importlib.util
import json
import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("cognac_compare_ab", REPO / "tools" / "compare_ab.py")
ab = importlib.util.module_from_spec(spec)
sys.modules["cognac_compare_ab"] = ab
spec.loader.exec_module(ab)
HEADER = list(ab.analyzer().SCHEMA)
SETTINGS = ("COGNAC_RESOLUTION=2560x1440 COGNAC_UPSCALER=dlss COGNAC_UPSCALER_SCALE=0.667 COGNAC_DLSS_PRESET=K "
            "COGNAC_SHARPENING=0.4 COGNAC_ANISOTROPY=16x COGNAC_FRAME_GENERATION=off")


def session(root: Path, name: str, interval_ms: float, seconds: float = 180, hitches: int = 0, settings: str = SETTINGS,
            exe: str = "A" * 64) -> Path:
    run = root / name
    run.mkdir(parents=True)
    count = int(seconds * 1000 / interval_ms)
    with open(run / "frames.csv", "w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, HEADER, restval="0")
        w.writeheader()
        w.writerow({"frame": 1, "t_us": 0, "interval_us": "", "draws": 0})
        clock = 0
        for i in range(count):
            us = 300_000 if hitches and i % (count // (hitches + 1)) == count // (hitches + 1) - 1 and i > 200 else int(interval_ms * 1000)
            clock += us
            w.writerow({"frame": i + 2, "t_us": clock, "interval_us": us, "draws": 7000})
    (run / "run.txt").write_text(f"label    {name}\nexe      {exe}\nexit     0\nset      {settings}\n", encoding="utf-8")
    return run


class Compare(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="cognac-ab-")
        self.base = Path(self._tmp.name)

    def tearDown(self):
        self._tmp.cleanup()

    def test_the_options_file_of_the_sessions_is_compared(self):
        a, b = session(self.base, "a", 50.0), session(self.base, "b", 50.0)
        (a / "options.ini").write_text("[picture]\n# a comment = 1\nlighting_quality = medium\npipeline_prewarm = off\n", encoding="utf-8")
        (b / "options.ini").write_text("[picture]\nlighting_quality = high\nLighting_Quality = medium\npipeline_prewarm = 1024\n", encoding="utf-8")
        picture, other = ab.differences([ab.measure(a), ab.measure(b)])
        self.assertEqual(picture, [])          # the later line of a row wins, and case does not matter
        self.assertEqual(other, ["options.ini, pipeline_prewarm: a = off, b = 1024"])
        (b / "options.ini").write_text("lighting_quality = high\n", encoding="utf-8")
        picture, other = ab.differences([ab.measure(a), ab.measure(b)])
        self.assertEqual(picture, ["options.ini, lighting_quality: a = medium, b = high"])
        with self.assertRaisesRegex(ab.Refused, "lighting_quality"):
            ab.report([ab.measure(a)], [ab.measure(b)])
        (b / "options.ini").unlink()
        picture, other = ab.differences([ab.measure(a), ab.measure(b)])
        self.assertEqual(picture, [])
        self.assertIn("not recorded in every run", other[0])

    def test_a_clear_gain_and_the_thresholds(self):
        a = [session(self.base, f"a{i}", ms, hitches=4) for i, ms in enumerate((60.0, 61.0, 62.0))]
        b = [session(self.base, f"b{i}", ms) for i, ms in enumerate((48.0, 47.5, 49.0))]
        text = ab.report([ab.measure(r) for r in a], [ab.measure(r) for r in b])
        fps = next(line for line in text.splitlines() if line.startswith("| FPS"))
        self.assertTrue(fps.endswith("| better |"), fps)
        self.assertIn("| The first frontier: 20 FPS (p95 ≤ 50,00 ms, 1 % low ≥ 17) | 0 of 3 | 3 of 3 |", text)
        self.assertIn("| Main objective: 25 FPS (p95 ≤ 40,00 ms, 1 % low ≥ 20) | 0 of 3 | 0 of 3 |", text)
        self.assertIn("Frames > 250 ms per minute", text)
        self.assertNotIn("We need confirmation", text)

    def test_a_difference_inside_the_spread_is_not_a_result(self):
        a = [session(self.base, f"a{i}", ms) for i, ms in enumerate((60.0, 64.0))]
        b = [session(self.base, f"b{i}", ms) for i, ms in enumerate((59.0, 62.0))]
        text = ab.report([ab.measure(r) for r in a], [ab.measure(r) for r in b])
        self.assertIn("within the spread", next(line for line in text.splitlines() if line.startswith("| FPS")))
        self.assertIn("at least three", text)

    def test_one_session_a_side_says_so(self):
        delta, words = ab.verdict([16.0], [20.0], True)
        self.assertAlmostEqual(delta, 4.0)
        self.assertIn("Unknown spread", words)
        self.assertEqual(ab.verdict([50.0, 51.0], [60.0, 61.0], False)[1], "worse")

    def test_other_picture_settings_are_refused(self):
        a = session(self.base, "a", 60.0)
        b = session(self.base, "b", 40.0, settings=SETTINGS.replace("0.667", "0.5").replace("COGNAC_", "LARP_"))
        measured = [ab.measure(a)], [ab.measure(b)]
        with self.assertRaises(ab.Refused) as caught:
            ab.report(*measured)
        self.assertIn("UPSCALER_SCALE", str(caught.exception))
        self.assertIn("The settings of the picture were different", ab.report(*measured, allow_different=True))

    def test_the_prefix_of_a_fork_is_no_difference_and_other_switches_are_listed(self):
        a = session(self.base, "a", 60.0)
        b = session(self.base, "b", 59.0, settings=SETTINGS.replace("COGNAC_", "VICTORIA_") + " COGNAC_KEPT_MIPS_MB=2048")
        text = ab.report([ab.measure(a)], [ab.measure(b)])
        self.assertIn("KEPT_MIPS_MB: a = not set, b = 2048", text)

    def test_a_session_without_the_world_is_refused(self):
        run = session(self.base, "menu", 8.0, seconds=3)
        rows = (run / "frames.csv").read_text(encoding="utf-8").replace(",7000,", ",20,")
        (run / "frames.csv").write_text(rows, encoding="utf-8")
        with self.assertRaises(ab.Refused):
            ab.measure(run)

    @unittest.skipUnless(sys.platform == "win32", "starts PowerShell")
    def test_driving_starts_each_side_in_turn_and_takes_its_session(self):
        roots = {}
        for side, ms in (("A", 60.0), ("B", 50.0)):
            root = self.base / f"runtime {side}"
            (root / "bin").mkdir(parents=True)
            (root / "bin" / "Cognac.exe").write_bytes(b"MZ")
            model = session(self.base, f"model-{side}", ms, seconds=20)
            (root / "bin" / "launch.ps1").write_text(
                "param([string]$CognacMode, [string]$Label)\n"
                "$run = Join-Path (Split-Path -Parent $PSScriptRoot) \"logs\\runs\\2026-01-01_00-00-00_$Label\"\n"
                "New-Item -ItemType Directory -Force $run | Out-Null\n"
                f"Copy-Item -Path '{model}\\*' -Destination $run\n"
                "Set-Content -LiteralPath (Join-Path $run 'mode.txt') -Value $CognacMode\n", encoding="utf-8-sig")
            roots[side] = root
        asked = []
        done = ab.drive(roots, "ABBA", "t", ask=asked.append, say=lambda *_: None)
        self.assertEqual(len(asked), 4)
        self.assertEqual([r.name.rsplit("_", 1)[1] for r in done["A"]], ["t-1A", "t-4A"])
        self.assertEqual([r.name.rsplit("_", 1)[1] for r in done["B"]], ["t-2B", "t-3B"])
        self.assertEqual((done["A"][0] / "mode.txt").read_text(encoding="utf-8-sig").strip(), "clear")


class TwoRuntimes(unittest.TestCase):
    """A session of the Cognac runtime (a) beside one of Cognac Next (b), with the files their own packages hold and
    the sharpness each ships: NIS 0.4 and RCAS 1."""
    PRESETS = {"a": REPO / "runtime-src" / "package" / "tools" / "presets", "b": REPO / "runtime-next" / "package" / "tools" / "presets"}
    # What runtime-next's launch.ps1 adds to every settings.ini.
    NEXT_ROWS = {"frame_warp": "off", "neural_rendering": "off", "neural_rendering_scale": "100%", "ray_reconstruction": "off"}
    # The sharpness of either side: the number differs, the picture does not.
    NUMBERS = "SHARPENING: a = 0.4, b = 1"

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="cognac-ab-")
        self.base, self.made = Path(self._tmp.name), 0

    def tearDown(self):
        self._tmp.cleanup()

    def next_session(self, root, name, *, switches="", preset="settings-metro.ini", rows=None, unread="COGNAC_TRAINER"):
        run = session(root, name, 45.0, seconds=20, settings=f"{SETTINGS} COGNAC_SHARPENING=1 {switches}")
        added = "".join(f"{key} = {value}\n" for key, value in {**self.NEXT_ROWS, **(rows or {})}.items())
        (run / "settings.ini").write_bytes((self.PRESETS["b"] / preset).read_bytes() + f"\n[picture]\n{added}".encode())
        with open(run / "run.txt", "a", encoding="utf-8") as stream:
            stream.write("runtime  Cognac Next - experimental build of VODKA v0.7.4 (18b1fcf)\n")
        (run / "play.log").write_text(
            "2026-12-16T10:00:01.000000Z  INFO Cognac::cognac: Cognac Next: COGNAC_* switches of the launch contract "
            f"read_as_larp=LARP_ANISOTROPY LARP_UPSCALER not_read_by_this_runtime={unread}\n", encoding="utf-8")
        return run

    def sides(self, preset="settings-metro.ini", *, set_a="", set_b="", rows_a="", rows_b=None, unread="COGNAC_TRAINER"):
        self.made += 1
        root = self.base / str(self.made)
        a = session(root, "a", 50.0, seconds=20, settings=f"{SETTINGS} {set_a}")
        (a / "options.ini").write_bytes((self.PRESETS["a"] / preset).read_bytes() + f"\n[picture]\n{rows_a}\n".encode())
        return [ab.measure(a), ab.measure(self.next_session(root, "b", switches=set_b, preset=preset, rows=rows_b, unread=unread))]

    def differences(self, *args, **more):
        return ab.differences(self.sides(*args, **more))

    def test_one_profile_on_both_runtimes_is_the_same_picture(self):
        presets = sorted(p.name for p in self.PRESETS["b"].glob("*.ini"))
        self.assertEqual(presets, ["settings-city-clear.ini", "settings-city-v2.ini", "settings-metro.ini"])
        for preset in presets:
            with self.subTest(preset=preset):
                sessions = self.sides(preset)
                self.assertEqual(ab.differences(sessions), ([], [self.NUMBERS]))
                # The launcher asks for the switches' differences alone as well.
                self.assertEqual(ab.differences([dict(s, options=None) for s in sessions]), ([], [self.NUMBERS]))
                text = ab.report(sessions[:1], sessions[1:])
                self.assertIn("- different: Cognac and Cognac Next\n- sharpness filters are different: Cognac — NIS 0.4, "
                              "Cognac Next — RCAS 1; Similar sharpening strength", text)

    def test_an_option_of_the_title_that_differs_is_refused_under_one_name(self):
        picture, _other = self.differences(rows_b={"vehicle_max_texture_quality": "low", "max_tex_upgrades_per_frame": "20"})
        self.assertEqual(picture, ["options.ini, vehicle_texture_limit: a = ultra, b = low"])

    def test_a_switch_cognac_next_does_not_read_counts_as_not_set(self):
        both = "COGNAC_CITY_DETAIL=1 COGNAC_KEPT_MIPS_MB=2560 COGNAC_RR= "
        found = self.differences(set_a=both, set_b=both, unread="COGNAC_CITY_DETAIL COGNAC_CITY_FPS")
        self.assertEqual(found, ([], ["CITY_DETAIL: a = 1, b = not set", self.NUMBERS]))

    def test_what_the_script_wrote_from_a_switch_is_said_once(self):
        warp = "COGNAC_FRAME_WARP=1 COGNAC_NEURAL_RENDERING=1 COGNAC_NEURAL_RENDERING_SCALE=50"
        rows = {"frame_warp": "on", "neural_rendering": "on", "neural_rendering_scale": "50%"}
        self.assertEqual(self.differences(set_a=warp, set_b=warp, rows_b=rows)[0], [])
        # Turned on in the game's own menu (F10 writes the file): no switch says it.
        self.assertEqual(self.differences(rows_b=rows)[0],
                         ["options.ini, frame_warp: a = not set, b = on", "options.ini, neural_rendering: a = not set, b = on",
                          "options.ini, neural_rendering_scale: a = not set, b = 50%"])

    def test_the_same_sharpness_by_two_filters_is_accepted_and_another_is_refused(self):
        def told(sessions):
            return (*ab.differences(sessions), [line for line in ab.between_runtimes(sessions) if "filter" in line])
        # One number on both sides, as before the two packages had numbers of their own: accepted, and said.
        picture, other, notes = told(self.sides(set_b="COGNAC_SHARPENING=0.4"))
        self.assertEqual((picture, other), ([], []))
        self.assertEqual(notes, ["sharpness filters are different: Cognac — NIS 0.4, Cognac Next — RCAS 0.4; They have different scales, "
                                 "NIS 0.4 roughly RCAS 1: on one side the picture is softer"])
        # Neither the same number nor the pair that was measured.
        self.assertEqual(told(self.sides(set_b="COGNAC_SHARPENING=0.6"))[0], ["SHARPENING: a = 0.4, b = 0.6"])
        # RCAS on both sides: its 0.4 is not its 1, and 1 on both is the same.
        rcas = "upscaler_sharpener = rcas"
        self.assertEqual(told(self.sides(rows_a=rcas)), (["SHARPENING: a = 0.4, b = 1"], [], told(self.sides(rows_a=rcas))[2]))
        self.assertEqual(told(self.sides(rows_a=rcas, set_a="COGNAC_SHARPENING=1")), ([], [], []))
        # CAS was not measured against anything.
        self.assertEqual(told(self.sides(set_b="COGNAC_SHARPENER=cas"))[0], ["SHARPENING: a = 0.4, b = 1"])
        # FSR brings its own filter, the same in both runtimes, and nothing is sharpened at 0.
        fsr = "COGNAC_UPSCALER=fsr"
        self.assertEqual(told(self.sides(set_a=fsr, set_b=fsr)), (["SHARPENING: a = 0.4, b = 1"], [], []))
        none = "COGNAC_SHARPENING=0"
        self.assertEqual(told(self.sides(set_a=none, set_b=none)), ([], [], []))
        off = "COGNAC_UPSCALER=off"
        self.assertEqual(told(self.sides(set_a=off, set_b=off)), ([], [self.NUMBERS], []))
        # The Cognac runtime has no switch of the filter: one set there makes its session nobody else's.
        stray = self.sides(set_a="COGNAC_SHARPENER=cas")
        self.assertEqual((told(stray)[:2], len(ab.between_runtimes(stray))), (([], [self.NUMBERS]), 2))

    def test_the_filter_is_a_picture_setting_within_one_runtime(self):
        a, b = session(self.base, "x", 50.0, seconds=20), session(self.base, "y", 50.0, seconds=20)
        for run, value in ((a, "nis"), (b, "rcas")):
            (run / "options.ini").write_text(f"upscaler_sharpener = {value}\n", encoding="utf-8")
        self.assertEqual(ab.differences([ab.measure(a), ab.measure(b)]), (["options.ini, upscaler_sharpener: x = nis, y = rcas"], []))
        (a / "options.ini").write_text("", encoding="utf-8")         # no row: the runtime's own filter
        self.assertEqual(len(ab.differences([ab.measure(a), ab.measure(b)])[0]), 1)
        (b / "options.ini").write_text("upscaler_sharpener = default\n", encoding="utf-8")
        self.assertEqual(ab.differences([ab.measure(a), ab.measure(b)]), ([], []))
        c, d = (ab.measure(self.next_session(self.base, name, **more)) for name, more in
                (("c", {}), ("d", {"rows": {"upscaler_sharpener": "cas"}})))
        self.assertEqual(ab.differences([c, d]), (["SHARPENER: c = rcas, d = cas"], []))
        self.assertEqual(ab.between_runtimes([c, d]), [])

    def test_a_row_at_the_layers_own_default_is_no_row(self):
        quiet = {"anisotropy_all": "off", "texture_pace": "off"}
        self.assertEqual(self.differences(rows_b=quiet), ([], [self.NUMBERS]))
        picture, other = self.differences(rows_b={"anisotropy_all": "on", "texture_pace": "on", "async_compute_enabled": "on"})
        self.assertEqual(picture, ["options.ini, anisotropy_all: a = not set, b = on"])
        self.assertEqual(other, [self.NUMBERS, "options.ini, async_compute_enabled: a = off, b = on",
                                 "options.ini, texture_pace: a = not set, b = on"])

    def test_the_names_of_the_rows_are_the_packages_own_table(self):
        spec = importlib.util.spec_from_file_location("cognac_package_next", REPO / "runtime-next" / "package-next.py")
        package = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(package)
        self.assertEqual(ab.VODKA_ROWS, {vodka: cognac for cognac, vodka in package.COGNAC_TO_VODKA.items()})

    def test_the_sharpness_the_packages_ship_is_the_pair_that_was_measured(self):
        shipped = [json.loads((REPO / runtime / "package" / "cognac-settings.json").read_text(encoding="utf-8"))["sharp"]
                   for runtime in ("runtime-src", "runtime-next")]
        self.assertEqual({("nis", shipped[0]), ("rcas", shipped[1])}, ab.ALIKE)


if __name__ == "__main__":
    unittest.main(verbosity=1)
