#!/usr/bin/env python3
"""The acceptance metrics of tools/analyze_frames.py, against figures worked out by hand.

    python -I tests/test_cognac_frame_metrics.py

No game, GPU or network: every input is written here.
"""
from __future__ import annotations

import csv
import importlib.util
import math
import os
import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
_spec = importlib.util.spec_from_file_location("analyze_frames", REPO / "tools" / "analyze_frames.py")
af = importlib.util.module_from_spec(_spec)
sys.modules["analyze_frames"] = af
_spec.loader.exec_module(af)

HEADER = list(af.SCHEMA)


def write_csv(folder: Path, rows: list[dict], header: list[str] | None = None, name: str = "frames.csv") -> Path:
    path = folder / name
    with path.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=header or HEADER, restval="0")
        writer.writeheader()
        writer.writerows(rows)
    return path


def frames(intervals_us: list[int], draws: int = 5000, first_frame: int = 2) -> list[dict]:
    """Rows as the runtime writes them: the first present has no interval."""
    rows = [{"frame": first_frame - 1, "t_us": 0, "interval_us": "", "draws": 0}]
    clock = 0
    for index, interval in enumerate(intervals_us):
        clock += interval
        rows.append({"frame": first_frame + index, "t_us": clock, "interval_us": interval, "draws": draws})
    return rows


class NearestRank(unittest.TestCase):
    def test_small_sample_by_hand(self):
        values = [10.0, 20.0, 30.0, 40.0, 50.0]
        # rank = ceil(p * 5): 0.5 -> 3, 0.9 -> 5, 0.95 -> 5, 0.2 -> 1, 0.21 -> 2
        self.assertEqual(af.percentile_rank(values, 0.50), 30.0)
        self.assertEqual(af.percentile_rank(values, 0.90), 50.0)
        self.assertEqual(af.percentile_rank(values, 0.95), 50.0)
        self.assertEqual(af.percentile_rank(values, 0.20), 10.0)
        self.assertEqual(af.percentile_rank(values, 0.21), 20.0)

    def test_one_value_and_none(self):
        self.assertEqual(af.percentile_rank([7.0], 0.999), 7.0)
        self.assertTrue(math.isnan(af.percentile_rank([], 0.5)))

    def test_hundred_values(self):
        values = [float(v) for v in range(1, 101)]
        self.assertEqual(af.percentile_rank(values, 0.95), 95.0)
        self.assertEqual(af.percentile_rank(values, 0.99), 99.0)
        self.assertEqual(af.percentile_rank(values, 0.999), 100.0)

    def test_it_is_not_the_interpolated_percentile(self):
        values = [10.0, 20.0, 30.0, 40.0]
        self.assertEqual(af.percentile_rank(values, 0.5), 20.0)     # the old rule gives 25.0
        self.assertEqual(af.percentile(values, 0.5), 25.0)


class Lows(unittest.TestCase):
    def test_tail_size_is_rounded_up(self):
        ms = [10.0] * 149 + [100.0]
        fps, tail = af.low_fps_rank(ms, 0.01)       # ceil(150 * 0.01) = 2 frames: 100 and 10
        self.assertEqual(tail, 2)
        self.assertAlmostEqual(fps, 1000.0 / 55.0)
        fps, tail = af.low_fps_rank(ms, 0.001)      # ceil(0.15) = 1 frame
        self.assertEqual(tail, 1)
        self.assertAlmostEqual(fps, 10.0)

    def test_a_short_scene_is_flagged_weak(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = write_csv(Path(tmp), frames([50_000] * 200))
            metrics = af.scene_metrics(af.load_rows(path).rows)
        self.assertEqual(metrics["low1_tail"], 2)
        self.assertTrue(metrics["weak_tail"])


class SceneFigures(unittest.TestCase):
    def test_fps_is_frames_over_the_sum_of_intervals(self):
        intervals = [40_000, 60_000, 50_000, 50_000]            # 0.2 s, 4 frames -> 20 FPS
        with tempfile.TemporaryDirectory() as tmp:
            loaded = af.load_rows(write_csv(Path(tmp), frames(intervals)))
        metrics = af.scene_metrics(loaded.rows)
        self.assertEqual(metrics["frames"], 4)
        self.assertAlmostEqual(metrics["fps"], 20.0)
        self.assertAlmostEqual(metrics["seconds"], 0.2)
        self.assertAlmostEqual(metrics["uncovered_seconds"], 0.0)
        self.assertEqual(metrics["p50"], 50.0)                   # rank ceil(0.5 * 4) = 2 of 40, 50, 50, 60
        self.assertEqual(metrics["p95"], 60.0)
        self.assertEqual(metrics["max"], 60.0)

    def test_hitch_rates_per_minute(self):
        # One minute: frames of exactly 50 ms, one short frame to make the total exact, and four long ones.
        long = [51_000, 120_000, 260_000, 600_000]
        rest = 60_000_000 - sum(long)
        count = rest // 50_000
        intervals = [50_000] * count + [rest - count * 50_000] + long
        with tempfile.TemporaryDirectory() as tmp:
            metrics = af.scene_metrics(af.load_rows(write_csv(Path(tmp), frames(intervals))).rows)
        self.assertAlmostEqual(metrics["seconds"], 60.0)
        over = metrics["over_per_minute"]
        self.assertAlmostEqual(over[50.0], 4.0)                   # 50.000 ms itself is not over 50
        self.assertAlmostEqual(over[66.7], 3.0)
        self.assertAlmostEqual(over[100.0], 3.0)
        self.assertAlmostEqual(over[200.0], 2.0)
        self.assertAlmostEqual(over[250.0], 2.0)
        self.assertAlmostEqual(over[500.0], 1.0)

    def test_adjacent_long_frames_are_one_event(self):
        intervals = [50_000, 150_000, 180_000, 50_000, 300_000, 50_000]
        with tempfile.TemporaryDirectory() as tmp:
            rows = af.load_rows(write_csv(Path(tmp), frames(intervals))).rows
        events = af.hitch_events(rows, 100.0)
        self.assertEqual([(e["first_frame"], e["frames"]) for e in events], [(3, 2), (6, 1)])
        self.assertAlmostEqual(events[0]["total_ms"], 330.0)
        self.assertAlmostEqual(events[0]["longest_ms"], 180.0)
        self.assertEqual(len(af.hitch_events(rows, 250.0)), 1)


class Windows(unittest.TestCase):
    def test_steady_rate(self):
        with tempfile.TemporaryDirectory() as tmp:
            rows = af.load_rows(write_csv(Path(tmp), frames([50_000] * 400))).rows    # 20 s at 20 FPS
        one = af.rolling(rows, 1.0)
        self.assertAlmostEqual(one["median_fps"], 20.0)
        self.assertAlmostEqual(one["worst_fps"], 20.0)
        self.assertAlmostEqual(one["below20"], 0.0)
        self.assertAlmostEqual(one["below25"], 1.0)
        self.assertIsNone(af.rolling(rows, 30.0))                 # the scene is shorter than the window

    def test_a_pause_shows_in_the_worst_window(self):
        intervals = [40_000] * 100 + [500_000] + [40_000] * 100   # 25 FPS with one half-second pause
        with tempfile.TemporaryDirectory() as tmp:
            rows = af.load_rows(write_csv(Path(tmp), frames(intervals))).rows
        one = af.rolling(rows, 1.0)
        # The window that ends with the pause holds the pause itself and the presents of the half second before
        # it: those that ended 0, 40, ... 480 ms before the pause began, 13 of them. 14 presents in one second.
        self.assertAlmostEqual(one["worst_fps"], 14.0)
        self.assertGreater(one["below20"], 0.0)
        self.assertGreater(one["longest_below20_s"], 0.5)
        self.assertAlmostEqual(one["median_fps"], 25.0)

    def test_a_frame_longer_than_the_window(self):
        intervals = [50_000] * 40 + [2_500_000] + [50_000] * 40
        with tempfile.TemporaryDirectory() as tmp:
            rows = af.load_rows(write_csv(Path(tmp), frames(intervals))).rows
        self.assertAlmostEqual(af.rolling(rows, 1.0)["worst_fps"], 0.4)


class Reading(unittest.TestCase):
    def test_reasons_for_rows_left_out(self):
        rows = frames([50_000, 50_000, 50_000, 50_000, 50_000])
        rows[2]["interval_us"] = 0                 # zero interval
        rows[3]["draws"] = "x"                     # unparsable
        rows.append(dict(rows[5]))                 # the same frame again
        with tempfile.TemporaryDirectory() as tmp:
            path = write_csv(Path(tmp), rows)
            with path.open("a", encoding="utf-8") as stream:
                stream.write("99,400000,50")       # the run was killed mid-line
            loaded = af.load_rows(path)
        self.assertEqual(loaded.schema, af.SCHEMA_NAME)
        self.assertEqual(len(loaded.rows), 3)
        self.assertEqual(loaded.excluded["no interval (first present)"], 1)
        self.assertEqual(loaded.excluded["zero or negative interval"], 1)
        self.assertEqual(loaded.excluded["unparsable number"], 1)
        self.assertEqual(loaded.excluded["duplicate frame"], 1)
        self.assertEqual(loaded.excluded["cut-off or malformed row"], 1)

    def test_empty_and_foreign_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            empty = Path(tmp) / "empty.csv"
            empty.write_bytes(b"")
            self.assertEqual(dict(af.load_rows(empty).excluded), {"empty file": 1})
            other = Path(tmp) / "other.csv"
            other.write_text("a,b\n1,2\n", encoding="utf-8")
            self.assertEqual(dict(af.load_rows(other).excluded), {"no required columns": 1})
            missing = af.load_rows(Path(tmp) / "none.csv")
            self.assertEqual(missing.rows, [])
            self.assertEqual(sum(missing.excluded.values()), 1)

    def test_an_older_schema_is_named_by_its_width(self):
        header = HEADER[:10]
        with tempfile.TemporaryDirectory() as tmp:
            loaded = af.load_rows(write_csv(Path(tmp), [{k: v for k, v in row.items() if k in header}
                                                        for row in frames([50_000] * 3)], header))
        self.assertEqual(loaded.schema, "frames-10")
        self.assertEqual(len(loaded.rows), 3)

    def test_the_file_of_a_build_before_the_last_two_columns(self):
        header = [name for name in HEADER if name not in ("tex_send_us", "heap_pass_us")]
        with tempfile.TemporaryDirectory() as tmp:
            loaded = af.load_rows(write_csv(Path(tmp), [{k: v for k, v in row.items() if k in header}
                                                        for row in frames([50_000] * 3)], header))
            other = af.load_rows(write_csv(Path(tmp), frames([50_000] * 3), [*header, "something_else"], "o.csv"))
        self.assertEqual(loaded.schema, "frames-20")
        self.assertEqual(other.schema, "frames-21 (other columns)")
        self.assertEqual((len(loaded.rows), len(other.rows)), (3, 3))

    def test_the_file_of_cognac_next_leaves_figures_it_does_not_have_empty(self):
        absent = ("layer_big_kb", "title_commit_kb", "title_heap_kb")
        rows = frames([50_000, 120_000, 50_000])
        for row in rows:
            row.update({name: "" for name in absent}, pc_made_kb=64)
        with tempfile.TemporaryDirectory() as tmp:
            path = write_csv(Path(tmp), rows)
            loaded = af.load_rows(path)
            listed = af.read_frames(path)
        self.assertEqual(loaded.schema, af.SCHEMA_NAME)
        self.assertEqual((len(loaded.rows), dict(loaded.excluded)), (3, {"no interval (first present)": 1}))
        for frame in listed:
            self.assertFalse(set(absent) & set(frame.extra))         # no value, not a zero
            self.assertEqual(frame.extra["pc_made_kb"], 64.0)
            self.assertEqual(frame.extra["guard_faults"], 0.0)       # a zero that was written stays one
        self.assertAlmostEqual(af.analyse(listed, 3000, 60.0)["fps"], 3 * 1000.0 / 220.0)

    def test_a_clock_that_goes_back_is_left_out(self):
        rows = frames([50_000] * 4)
        rows[3]["t_us"] = 10
        with tempfile.TemporaryDirectory() as tmp:
            loaded = af.load_rows(write_csv(Path(tmp), rows))
        self.assertEqual(loaded.excluded["clock went back"], 1)


class Scenes(unittest.TestCase):
    def run_rows(self):
        menu = [{"frame": 1, "t_us": 0, "interval_us": "", "draws": 0}]
        clock, frame = 0, 2
        plan = [(8_000, 20, 100)] + [(1_300_000, 4000, 1)] + [(60_000, 7000, 120)] + [(60_000, 900, 3)] \
            + [(60_000, 7000, 40)] + [(8_000, 30, 50)]
        for interval, draws, count in plan:
            for _ in range(count):
                clock += interval
                menu.append({"frame": frame, "t_us": clock, "interval_us": interval, "draws": draws})
                frame += 1
        return menu

    def test_scenes_keep_low_draw_frames_inside_the_world(self):
        with tempfile.TemporaryDirectory() as tmp:
            rows = af.load_rows(write_csv(Path(tmp), self.run_rows())).rows
        scenes = af.auto_scenes(rows, 3000)
        self.assertEqual(len(scenes["load"]), 100)
        self.assertEqual(len(scenes["filter"]), 1 + 120 + 40)       # the three 900-draw frames are dropped
        self.assertEqual(scenes["entry"][0].interval_us, 1_300_000)
        world_and_entry = len(scenes["entry"]) + len(scenes["world"])
        self.assertEqual(world_and_entry, 1 + 120 + 3 + 40)          # ...and kept here
        self.assertTrue(all(row.frame > scenes["entry"][-1].frame for row in scenes["world"]))
        self.assertNotIn(1_300_000, [row.interval_us for row in scenes["world"]])

    def test_named_scenes_by_log_seconds(self):
        with tempfile.TemporaryDirectory() as tmp:
            rows = af.load_rows(write_csv(Path(tmp), frames([100_000] * 50))).rows
        named = af.named_scenes(rows, {"centre": [1.0, 2.0]})
        self.assertEqual(len(named["centre"]), 10)

    def test_baseline_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            run = Path(tmp) / "2026-01-01_00-00-00_test"
            run.mkdir()
            path = write_csv(run, self.run_rows())
            out = Path(tmp) / "out"
            written = af.write_baseline([path], out, 3000, {})
            self.assertEqual(written, 4)                             # filter, load, entry, world
            with (out / "baseline.csv").open(encoding="utf-8", newline="") as stream:
                table = list(csv.DictReader(stream))
            self.assertEqual([row["scene"] for row in table], ["filter", "load", "entry", "world"])
            self.assertTrue(all(row["method"] == af.METHOD_ID for row in table))
            world = table[3]
            self.assertAlmostEqual(float(world["fps"]), 1000.0 / 60.0, places=2)
            text = (out / "baseline.md").read_text(encoding="utf-8")
            self.assertIn("2026-01-01_00-00-00_test", text)
            self.assertIn("no interval (first present): 1", text)


if __name__ == "__main__":
    os.environ.setdefault("PYTHONUTF8", "1")
    unittest.main(verbosity=1)
