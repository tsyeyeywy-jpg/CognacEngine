#!/usr/bin/env python3
"""tools/compare_ab.py: two runtimes on the same route, from made-up sessions in the temp folder.

    python -I tests/test_cognac_compare_ab.py

No game: the "runtimes" of the driving test are folders whose bin\\launch.ps1 writes a small session and ends.
"""
from __future__ import annotations

import csv
import importlib.util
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
        self.assertIn("записан не во всех заездах", other[0])

    def test_a_clear_gain_and_the_thresholds(self):
        a = [session(self.base, f"a{i}", ms, hitches=4) for i, ms in enumerate((60.0, 61.0, 62.0))]
        b = [session(self.base, f"b{i}", ms) for i, ms in enumerate((48.0, 47.5, 49.0))]
        text = ab.report([ab.measure(r) for r in a], [ab.measure(r) for r in b])
        fps = next(line for line in text.splitlines() if line.startswith("| FPS"))
        self.assertTrue(fps.endswith("| лучше |"), fps)
        self.assertIn("| Первый рубеж: 20 FPS (p95 ≤ 50,00 мс, 1 % low ≥ 17) | 0 из 3 | 3 из 3 |", text)
        self.assertIn("| Основная цель: 25 FPS (p95 ≤ 40,00 мс, 1 % low ≥ 20) | 0 из 3 | 0 из 3 |", text)
        self.assertIn("кадров > 250 мс в минуту", text)
        self.assertNotIn("Для подтверждения нужно", text)

    def test_a_difference_inside_the_spread_is_not_a_result(self):
        a = [session(self.base, f"a{i}", ms) for i, ms in enumerate((60.0, 64.0))]
        b = [session(self.base, f"b{i}", ms) for i, ms in enumerate((59.0, 62.0))]
        text = ab.report([ab.measure(r) for r in a], [ab.measure(r) for r in b])
        self.assertIn("в пределах разброса", next(line for line in text.splitlines() if line.startswith("| FPS")))
        self.assertIn("не меньше трёх", text)

    def test_one_session_a_side_says_so(self):
        delta, words = ab.verdict([16.0], [20.0], True)
        self.assertAlmostEqual(delta, 4.0)
        self.assertIn("разброс неизвестен", words)
        self.assertEqual(ab.verdict([50.0, 51.0], [60.0, 61.0], False)[1], "хуже")

    def test_other_picture_settings_are_refused(self):
        a = session(self.base, "a", 60.0)
        b = session(self.base, "b", 40.0, settings=SETTINGS.replace("0.667", "0.5").replace("COGNAC_", "LARP_"))
        measured = [ab.measure(a)], [ab.measure(b)]
        with self.assertRaises(ab.Refused) as caught:
            ab.report(*measured)
        self.assertIn("UPSCALER_SCALE", str(caught.exception))
        self.assertIn("Настройки картинки различались", ab.report(*measured, allow_different=True))

    def test_the_prefix_of_a_fork_is_no_difference_and_other_switches_are_listed(self):
        a = session(self.base, "a", 60.0)
        b = session(self.base, "b", 59.0, settings=SETTINGS.replace("COGNAC_", "VICTORIA_") + " COGNAC_KEPT_MIPS_MB=2048")
        text = ab.report([ab.measure(a)], [ab.measure(b)])
        self.assertIn("KEPT_MIPS_MB: a = не задано, b = 2048", text)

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


if __name__ == "__main__":
    unittest.main(verbosity=1)
