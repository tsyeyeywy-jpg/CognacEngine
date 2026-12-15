#!/usr/bin/env python3
"""Cognac frame-time analyser for logs/frames.csv and logs/runs/*/frames.csv.

Standard library only. Reads the per-present CSV the runtime writes (COGNAC_FRAME_TIMES) and prints, for each file,
measured statistics of the in-world part of the run (frames with at least --min-draws draw calls, so menus,
loading screens and the map are left out):

  FPS (frames / wall time), median, P95, P99, 1% low and 0.1% low FPS, the share of frames within the 25/27/30 FPS
  budgets, the count of frames longer than 60 and 100 ms, and what coincided with the long frames: pipeline waits,
  CPU preparation, GPU waits, page faults, translated shaders and memory growth.

Usage:
  python tools/analyze_frames.py D:\\CognacEngine-3060\\logs\\runs [--min-draws 3000] [--markdown] [--long 60]
  python tools/analyze_frames.py D:\\CognacEngine-3060\\logs\\frames.csv --long-list 20

Nothing here is estimated: every number is computed from the CSV rows. Scenes of different runs differ, so two runs
are comparable only when they were recorded on the same route.
"""
from __future__ import annotations

import argparse
from collections import Counter
import re
import csv
import math
import statistics
import sys
from dataclasses import dataclass, field
from pathlib import Path

BUDGETS_MS = {"25 FPS": 40.0, "27 FPS": 1000 / 27, "30 FPS": 1000 / 30}


@dataclass
class Frame:
    index: int
    interval_ms: float
    draws: int
    pipeline_wait_ms: float
    prep_ms: float
    gpu_wait_ms: float
    faults: int
    translated: int
    present_ms: float
    extra: dict = field(default_factory=dict)


def _num(row: dict, key: str, scale: float = 1.0) -> float:
    value = row.get(key)
    if value in (None, ""):
        return 0.0
    try:
        return float(value) * scale
    except ValueError:
        return 0.0


def read_frames(path: Path) -> list[Frame]:
    frames: list[Frame] = []
    with path.open(newline="", encoding="utf-8", errors="replace") as stream:
        reader = csv.DictReader(stream)
        for row in reader:
            if not row.get("interval_us"):
                continue
            try:
                index = int(row.get("frame") or 0)
            except ValueError:
                continue
            frames.append(Frame(
                index=index,
                interval_ms=_num(row, "interval_us", 1e-3),
                draws=int(_num(row, "draws")),
                pipeline_wait_ms=_num(row, "pipeline_wait_us", 1e-3),
                prep_ms=_num(row, "prep_us", 1e-3),
                gpu_wait_ms=_num(row, "gpu_wait_us", 1e-3),
                faults=int(_num(row, "faults")),
                translated=int(_num(row, "translated")),
                present_ms=_num(row, "present_us", 1e-3),
                # An empty cell is a figure this runtime does not have (Cognac Next): no value, not a zero.
                extra={k: _num(row, k) for k in ("title_commit_kb", "title_heap_kb", "layer_big_kb", "pc_made_kb",
                                                 "guard_faults", "first_binds", "remapped", "title_wait_us",
                                                 "tex_send_us", "heap_pass_us")
                       if row.get(k) not in (None, "")},
            ))
    return frames


def percentile(sorted_values: list[float], q: float) -> float:
    if not sorted_values:
        return math.nan
    k = (len(sorted_values) - 1) * q
    lo, hi = math.floor(k), math.ceil(k)
    if lo == hi:
        return sorted_values[lo]
    return sorted_values[lo] + (sorted_values[hi] - sorted_values[lo]) * (k - lo)


def low_fps(intervals: list[float], share: float) -> float:
    """FPS of the slowest `share` of frames (the usual '1% low': the mean frame time of the worst 1%)."""
    if not intervals:
        return math.nan
    worst = sorted(intervals, reverse=True)
    count = max(1, int(len(worst) * share))
    return 1000.0 / statistics.fmean(worst[:count])


def analyse(frames: list[Frame], min_draws: int, long_ms: float) -> dict:
    play = [f for f in frames if f.draws >= min_draws and f.interval_ms > 0]
    if not play:
        return {"frames": 0}
    intervals = [f.interval_ms for f in play]
    ordered = sorted(intervals)
    total_ms = sum(intervals)
    long_frames = [f for f in play if f.interval_ms >= long_ms]

    def share(pred) -> float:
        return 100.0 * sum(1 for f in long_frames if pred(f)) / len(long_frames) if long_frames else 0.0

    normal_faults = statistics.median([f.faults for f in play]) if play else 0
    return {
        "frames": len(play),
        "fps": 1000.0 * len(play) / total_ms,
        "median": statistics.median(intervals),
        "p95": percentile(ordered, 0.95),
        "p99": percentile(ordered, 0.99),
        "low1": low_fps(intervals, 0.01),
        "low01": low_fps(intervals, 0.001),
        "budgets": {name: 100.0 * sum(1 for x in intervals if x <= ms) / len(intervals)
                    for name, ms in BUDGETS_MS.items()},
        "over60": sum(1 for x in intervals if x > 60.0),
        "over100": sum(1 for x in intervals if x > 100.0),
        "draws_median": statistics.median([f.draws for f in play]),
        "gpu_wait_median": statistics.median([f.gpu_wait_ms for f in play]),
        "prep_median": statistics.median([f.prep_ms for f in play]),
        "long": len(long_frames),
        "long_with_pipeline_wait": share(lambda f: f.pipeline_wait_ms > 1.0),
        "long_with_translation": share(lambda f: f.translated > 0),
        "long_with_fault_burst": share(lambda f: f.faults > max(64, 4 * normal_faults)),
        "long_with_gpu_wait": share(lambda f: f.gpu_wait_ms > 0.5 * f.interval_ms),
        "long_with_prep": share(lambda f: f.prep_ms > 0.5 * f.interval_ms),
        "faults_median": normal_faults,
        "long_list": sorted(long_frames, key=lambda f: f.interval_ms, reverse=True),
    }


FAULT_SITE_RX = re.compile(r'\[(\d+) at ([^+\]]+)\+0x[0-9a-f]+, thread \d+ "([^"]*)", first sample (\w+)')
STORM_RX = re.compile(r"a frame with (\d+) page faults .*?frame (\d+), ([\d.]+) ms")
ANSI_RX = re.compile(r"\x1b\[[0-9;]*m")


def fault_sources(log: Path) -> dict | None:
    """Where the process's page faults came from, from a run's play.log.

    Reads the lines of COGNAC_FAULT_SITES=1 ("fault sites frame N: ... [count at module+off, thread id "name", ...]")
    and the frame-time lines of frames with a page-fault burst ("a frame with N page faults ..."). The samples are
    the working-set additions the system recorded (GetWsChangesEx), the five most frequent sites of each frame:
    shares name the code that touched fresh pages, not the time it took.
    """
    if not log.is_file():
        return None
    modules: Counter = Counter()
    threads: Counter = Counter()
    site_frames = 0
    storms: list[tuple[int, float, int]] = []
    with log.open(encoding="utf-8", errors="replace") as fh:
        for line in fh:
            if "fault sites frame" in line:
                items = FAULT_SITE_RX.findall(ANSI_RX.sub("", line))
                if items:
                    site_frames += 1
                for count, module, name, _kind in items:
                    modules[module] += int(count)
                    threads[(module, re.sub(r"\b\d+\b", "N", name) or "(unnamed)")] += int(count)
            elif "page faults (" in line and "a frame with" in line:
                m = STORM_RX.search(ANSI_RX.sub("", line))
                if m:
                    storms.append((int(m[2]), float(m[3]), int(m[1])))
    if not site_frames and not storms:
        return None
    return {"site_frames": site_frames, "modules": modules, "threads": threads, "storms": storms}


def print_fault_sources(src: dict) -> None:
    storms = src["storms"]
    if storms:
        slow = [s for s in storms if s[1] >= 60.0]
        print(f"   page-fault burst lines: {len(storms)} (of them >= 60 ms: {len(slow)}),"
              f" faults median {sorted(s[2] for s in storms)[len(storms) // 2]}")
    total = sum(src["modules"].values())
    if not total:
        print("   fault sites: none recorded (run with COGNAC_FAULT_SITES=1 to name them)")
        return
    print(f"   fault sites (COGNAC_FAULT_SITES, {src['site_frames']} frames, {total} samples):")
    for module, n in src["modules"].most_common(6):
        print(f"     {module:32s} {n:7d}  {100 * n / total:5.1f}%")
    print("   by thread:")
    for (module, name), n in src["threads"].most_common(8):
        print(f"     {module:32s} {name:28s} {n:7d}  {100 * n / total:5.1f}%")


# ---------------------------------------------------------------------------------------------------------------
# Acceptance metrics ("method tz-1"): the rules the 2K acceptance thresholds are checked with.
#
#   FPS         1 000 000 * N / sum(interval_us)
#   percentiles nearest upper rank: the value at 1-based rank ceil(p * N) of the ascending frame times
#   1% low      1000 / mean of the worst ceil(N * share) frame times in ms
#   hitches     frames over 50, 66.7, 100, 200, 250 and 500 ms per minute; adjacent long frames form one event
#   windows     sliding windows of 1, 5 and 30 s by time: median and worst window, time below 20 and 25 FPS
#   scenes      every frame between a scene's bounds counts, also one with few draw calls
#
# The frames.csv columns, one row per present, written by larp-gpu frametimes.rs: schema "frames-22", and "frames-20"
# of builds before the last two columns. New columns are added at the end; every reader goes by name. Cognac Next
# writes the same columns and leaves the ones it has no figure for (layer_big_kb, title_commit_kb, title_heap_kb) empty.
# Times are microseconds, sizes KiB, the rest are counts of that one frame.
METHOD_ID = "tz-1"
SCHEMA_NAME = "frames-22"
SCHEMA = {
    "frame": "index of the present, from 1", "t_us": "time of the present since the first one, us",
    "interval_us": "time since the previous present, us (empty on the first row)", "draws": "draw calls",
    "pipeline_wait_us": "time draws waited for a pipeline, us", "pipelines_in_play": "pipelines made during play",
    "prep_us": "CPU time of preparing draws, us", "gpu_wait_us": "time waited for the card's queue, us",
    "dropped": "draws left out", "translated": "shaders translated", "present_us": "time inside Present, us",
    "faults": "page faults of the process", "remapped": "remapped pages", "title_wait_us": "time the title waited, us",
    "pc_made_kb": "private commit growth, KiB", "guard_faults": "guard-page faults", "layer_big_kb": "large layer allocations, KiB",
    "title_commit_kb": "the title's commit, KiB", "title_heap_kb": "the title's heap, KiB",
    "first_binds": "pipelines bound for the first time",
    "tex_send_us": "time the submitting thread spent sending streamed textures before the lists, us (not in prep_us)",
    "heap_pass_us": "time a recording thread spent bringing the buffer views picked by index up to date, us",
}
REQUIRED_COLUMNS = ("frame", "t_us", "interval_us", "draws")
HITCH_THRESHOLDS_MS = (50.0, 66.7, 100.0, 200.0, 250.0, 500.0)
WINDOWS_S = (1.0, 5.0, 30.0)
# Fewer worst frames than this make a "low" figure a statement about a handful of frames.
WEAK_TAIL = 10


@dataclass
class Row:
    frame: int
    t_us: int
    interval_us: int
    draws: int
    values: dict


@dataclass
class Loaded:
    rows: list
    excluded: Counter
    columns: list
    schema: str


def load_rows(path: Path) -> Loaded:
    """Reads a frames.csv, keeping every usable row and counting the rest by reason.

    Left out: the first row (no interval), rows cut off mid-line, rows whose numbers do not parse, zero or negative
    intervals, a frame number seen before, and a row whose clock went back. An empty file or one without the
    required columns gives no rows and one "reason" for the whole file.
    """
    excluded: Counter = Counter()
    rows: list[Row] = []
    try:
        stream = path.open(newline="", encoding="utf-8-sig", errors="replace")
    except OSError as err:
        excluded[f"unreadable: {err.__class__.__name__}"] += 1
        return Loaded(rows, excluded, [], "none")
    with stream:
        reader = csv.DictReader(stream)
        columns = list(reader.fieldnames or [])
        if not columns:
            excluded["empty file"] += 1
            return Loaded(rows, excluded, columns, "none")
        if not set(REQUIRED_COLUMNS).issubset(columns):
            excluded["no required columns"] += 1
            return Loaded(rows, excluded, columns, "unknown")
        known = list(SCHEMA)
        schema = f"frames-{len(columns)}" + ("" if columns == known[:len(columns)] else " (other columns)")
        seen: set[int] = set()
        last_t = None
        try:
            for raw in reader:
                if None in raw or any(value is None for value in raw.values()):
                    excluded["cut-off or malformed row"] += 1
                    continue
                if raw["interval_us"] == "":
                    excluded["no interval (first present)"] += 1
                    continue
                try:
                    frame, t_us = int(raw["frame"]), int(raw["t_us"])
                    interval, draws = int(raw["interval_us"]), int(raw["draws"])
                except ValueError:
                    excluded["unparsable number"] += 1
                    continue
                if interval <= 0:
                    excluded["zero or negative interval"] += 1
                    continue
                if frame in seen:
                    excluded["duplicate frame"] += 1
                    continue
                if last_t is not None and t_us < last_t:
                    excluded["clock went back"] += 1
                    continue
                seen.add(frame)
                last_t = t_us
                rows.append(Row(frame, t_us, interval, draws, raw))
        except csv.Error:
            excluded["csv error"] += 1
    return Loaded(rows, excluded, columns, schema)


def percentile_rank(ascending: list[float], p: float) -> float:
    """Nearest upper rank: the value at 1-based rank ceil(p * N)."""
    if not ascending:
        return math.nan
    rank = min(len(ascending), max(1, math.ceil(p * len(ascending))))
    return ascending[rank - 1]


def low_fps_rank(intervals_ms: list[float], share: float) -> tuple[float, int]:
    """(FPS of the worst ceil(N * share) frames, how many frames that was)."""
    if not intervals_ms:
        return math.nan, 0
    count = min(len(intervals_ms), max(1, math.ceil(len(intervals_ms) * share)))
    worst = sorted(intervals_ms, reverse=True)[:count]
    return 1000.0 / statistics.fmean(worst), count


def hitch_events(rows: list[Row], threshold_ms: float) -> list[dict]:
    """Runs of adjacent frames longer than the threshold, each run one event."""
    events: list[dict] = []
    run: list[Row] = []
    for row in rows + [None]:
        if row is not None and row.interval_us / 1000.0 > threshold_ms and (not run or row.frame == run[-1].frame + 1):
            run.append(row)
            continue
        if run:
            events.append({"first_frame": run[0].frame, "frames": len(run),
                           "total_ms": sum(r.interval_us for r in run) / 1000.0,
                           "longest_ms": max(r.interval_us for r in run) / 1000.0,
                           "t_s": run[0].t_us / 1e6})
            run = []
        if row is not None and row.interval_us / 1000.0 > threshold_ms:
            run = [row]
    return events


def rolling(rows: list[Row], window_s: float) -> dict | None:
    """Frame rate in a sliding window of `window_s` seconds of the scene's own time.

    The scene's time is the sum of its intervals, so a scene cut out of a run has no gaps. One window ends at each
    present and holds the presents of the last `window_s` seconds: its rate is their count over the window.
    Windows start once the scene is one window old. A frame longer than the window gives a rate of one frame per
    its own length. Shares are by time: each window weighs the interval of the frame that ended it.
    """
    window_us = window_s * 1e6
    ends: list[float] = []
    clock = 0.0
    for row in rows:
        clock += row.interval_us
        ends.append(clock)
    if not ends or ends[-1] < window_us:
        return None
    rates: list[float] = []
    weights: list[float] = []
    first = 0
    for index, end in enumerate(ends):
        if end < window_us:
            continue
        while ends[first] <= end - window_us:
            first += 1
        count = index - first + 1
        longest = rows[index].interval_us
        rate = min(count / window_s, 1e6 / longest) if longest > window_us else count / window_s
        rates.append(rate)
        weights.append(rows[index].interval_us)
    total = sum(weights)
    below = {limit: sum(w for r, w in zip(rates, weights) if r < limit) / total for limit in (20.0, 25.0)}
    longest_low = current = 0.0
    for rate, weight in zip(rates, weights):
        current = current + weight if rate < 20.0 else 0.0
        longest_low = max(longest_low, current)
    return {"median_fps": statistics.median(rates), "worst_fps": min(rates), "below20": below[20.0],
            "below25": below[25.0], "longest_below20_s": longest_low / 1e6, "windows": len(rates)}


def scene_metrics(rows: list[Row]) -> dict:
    """The acceptance figures of one scene: every row given counts."""
    if not rows:
        return {"frames": 0}
    ms = [row.interval_us / 1000.0 for row in rows]
    ascending = sorted(ms)
    total_us = sum(row.interval_us for row in rows)
    minutes = total_us / 6e7
    low1, tail1 = low_fps_rank(ms, 0.01)
    low01, tail01 = low_fps_rank(ms, 0.001)
    # Time by the log's own clock against the sum of the intervals: the difference is time the rows do not cover.
    clock_us = rows[-1].t_us - rows[0].t_us + rows[0].interval_us
    result = {
        "frames": len(rows), "seconds": total_us / 1e6, "fps": 1e6 * len(rows) / total_us,
        "clock_seconds": clock_us / 1e6, "uncovered_seconds": (clock_us - total_us) / 1e6,
        "p50": percentile_rank(ascending, 0.50), "p90": percentile_rank(ascending, 0.90),
        "p95": percentile_rank(ascending, 0.95), "p99": percentile_rank(ascending, 0.99),
        "p999": percentile_rank(ascending, 0.999), "max": ascending[-1],
        "low1": low1, "low1_tail": tail1, "low01": low01, "low01_tail": tail01,
        "weak_tail": tail1 < WEAK_TAIL,
        "over": {limit: sum(1 for x in ms if x > limit) for limit in HITCH_THRESHOLDS_MS},
        "over_per_minute": {limit: sum(1 for x in ms if x > limit) / minutes for limit in HITCH_THRESHOLDS_MS},
        "events": {limit: len(hitch_events(rows, limit)) for limit in (100.0, 250.0)},
        "windows": {window: rolling(rows, window) for window in WINDOWS_S},
        "draws_median": statistics.median(row.draws for row in rows),
    }
    return result


def world_span(rows: list[Row], min_draws: int) -> tuple[int, int] | None:
    """Indexes of the first and the last row with at least `min_draws` draws: the in-world part of a run."""
    hits = [index for index, row in enumerate(rows) if row.draws >= min_draws]
    return (hits[0], hits[-1]) if hits else None


def auto_scenes(rows: list[Row], min_draws: int, entry_s: float = 5.0) -> dict[str, list[Row]]:
    """The scenes a log can mark by itself.

    `filter`  only the rows with at least `min_draws` draws over the whole run: the rule of the earlier reports,
              kept to reproduce them (it drops the menu, the map and any frame with few draws, also mid-scene).
    `load`    everything before the first in-world frame.
    `entry`   the first `entry_s` seconds in the world (the first bindings of the world's pipelines).
    `world`   every frame from `entry_s` seconds after the first in-world frame to the last in-world frame.
    What a log cannot tell — the city centre, fast driving, an interior — needs bounds from the recording: --scenes.
    """
    scenes: dict[str, list[Row]] = {"filter": [row for row in rows if row.draws >= min_draws]}
    span = world_span(rows, min_draws)
    if span is None:
        return scenes
    first, last = span
    scenes["load"] = rows[:first]
    entry_end = rows[first].t_us + entry_s * 1e6
    cut = first
    while cut <= last and rows[cut].t_us < entry_end:
        cut += 1
    scenes["entry"] = rows[first:cut]
    scenes["world"] = rows[cut:last + 1]
    return scenes


def named_scenes(rows: list[Row], bounds: dict) -> dict[str, list[Row]]:
    """Scenes by bounds in seconds of the log's clock: {"centre": [210.0, 300.0], ...}."""
    return {name: [row for row in rows if start * 1e6 <= row.t_us < end * 1e6]
            for name, (start, end) in bounds.items()}


BASELINE_FIELDS = ["run", "scene", "method", "schema", "frames", "seconds", "fps", "p50_ms", "p90_ms", "p95_ms",
                   "p99_ms", "p999_ms", "max_ms", "low1_fps", "low1_tail", "low01_fps", "low01_tail",
                   "over50_per_min", "over66_7_per_min", "over100_per_min", "over200_per_min", "over250_per_min",
                   "over500_per_min", "events100", "events250", "w1_median_fps", "w1_worst_fps", "w5_median_fps",
                   "w5_worst_fps", "w30_median_fps", "w30_worst_fps", "below20_share_w1", "below25_share_w1",
                   "longest_below20_s_w1", "uncovered_seconds", "draws_median", "excluded_rows", "source"]


def baseline_row(run: str, scene: str, metrics: dict, loaded: Loaded, source: Path) -> dict:
    def window(seconds: float, key: str):
        data = metrics["windows"].get(seconds)
        return "" if data is None else round(data[key], 4)

    per_minute = metrics["over_per_minute"]
    return {
        "run": run, "scene": scene, "method": METHOD_ID, "schema": loaded.schema, "frames": metrics["frames"],
        "seconds": round(metrics["seconds"], 3), "fps": round(metrics["fps"], 3),
        "p50_ms": round(metrics["p50"], 3), "p90_ms": round(metrics["p90"], 3), "p95_ms": round(metrics["p95"], 3),
        "p99_ms": round(metrics["p99"], 3), "p999_ms": round(metrics["p999"], 3), "max_ms": round(metrics["max"], 3),
        "low1_fps": round(metrics["low1"], 3), "low1_tail": metrics["low1_tail"],
        "low01_fps": round(metrics["low01"], 3), "low01_tail": metrics["low01_tail"],
        "over50_per_min": round(per_minute[50.0], 3), "over66_7_per_min": round(per_minute[66.7], 3),
        "over100_per_min": round(per_minute[100.0], 3), "over200_per_min": round(per_minute[200.0], 3),
        "over250_per_min": round(per_minute[250.0], 3), "over500_per_min": round(per_minute[500.0], 3),
        "events100": metrics["events"][100.0], "events250": metrics["events"][250.0],
        "w1_median_fps": window(1.0, "median_fps"), "w1_worst_fps": window(1.0, "worst_fps"),
        "w5_median_fps": window(5.0, "median_fps"), "w5_worst_fps": window(5.0, "worst_fps"),
        "w30_median_fps": window(30.0, "median_fps"), "w30_worst_fps": window(30.0, "worst_fps"),
        "below20_share_w1": window(1.0, "below20"), "below25_share_w1": window(1.0, "below25"),
        "longest_below20_s_w1": window(1.0, "longest_below20_s"),
        "uncovered_seconds": round(metrics["uncovered_seconds"], 3), "draws_median": metrics["draws_median"],
        "excluded_rows": sum(loaded.excluded.values()), "source": str(source),
    }


def write_baseline(files: list[Path], out_dir: Path, min_draws: int, scene_bounds: dict) -> int:
    """Writes baseline.csv and baseline.md for the given frames.csv files. Returns how many rows it wrote."""
    out_dir.mkdir(parents=True, exist_ok=True)
    table: list[dict] = []
    notes: list[str] = []
    for path in files:
        run = path.parent.name if path.name == "frames.csv" else path.stem
        loaded = load_rows(path)
        reasons = ", ".join(f"{reason}: {count}" for reason, count in sorted(loaded.excluded.items())) or "none"
        notes.append(f"- `{run}`: schema {loaded.schema}, rows kept {len(loaded.rows)}, left out — {reasons}")
        if not loaded.rows:
            continue
        scenes = auto_scenes(loaded.rows, min_draws)
        scenes.update(named_scenes(loaded.rows, scene_bounds.get(run, {})))
        for scene, rows in scenes.items():
            if rows:
                table.append(baseline_row(run, scene, scene_metrics(rows), loaded, path))
    with (out_dir / "baseline.csv").open("w", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=BASELINE_FIELDS)
        writer.writeheader()
        writer.writerows(table)
    lines = [
        "# Baseline frame metrics", "",
        f"Method `{METHOD_ID}`: FPS = 1 000 000 × N / Σ interval_us; percentiles by nearest upper rank ceil(p × N);",
        "1% / 0.1% low = 1000 / mean of the worst ceil(N × share) frame times; sliding windows by the scene's time.",
        f"Scenes: `filter` = rows with draws ≥ {min_draws} over the whole run (the earlier reports' rule),",
        "`load` = before the first in-world frame, `entry` = the first 5 s in the world, `world` = every frame after",
        "that up to the last in-world frame. Other scenes need bounds from a recording (`--scenes`).", "",
        "| Run | Scene | Frames | s | FPS | p50 | p95 | p99 | max | 1% low (n) | 0.1% low (n) | >100/min | >250/min |"
        " worst 1 s | worst 5 s | <20 FPS time |",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|---|---|---:|---:|---:|---:|---:|",
    ]
    for row in table:
        def cell(key: str, digits: int = 2) -> str:
            value = row[key]
            return "—" if value == "" else f"{value:.{digits}f}"

        below = "—" if row["below20_share_w1"] == "" else f"{100 * row['below20_share_w1']:.1f}%"
        lines.append(
            f"| {row['run']} | {row['scene']} | {row['frames']} | {row['seconds']:.1f} | {row['fps']:.2f} |"
            f" {row['p50_ms']:.2f} | {row['p95_ms']:.2f} | {row['p99_ms']:.2f} | {row['max_ms']:.2f} |"
            f" {row['low1_fps']:.2f} ({row['low1_tail']}) | {row['low01_fps']:.2f} ({row['low01_tail']}) |"
            f" {row['over100_per_min']:.2f} | {row['over250_per_min']:.2f} | {cell('w1_worst_fps')} |"
            f" {cell('w5_worst_fps')} | {below} |")
    lines += ["", f"A low figure from fewer than {WEAK_TAIL} frames (n) describes those few frames, not the scene.", "",
              "## Sources and rows left out", ""] + notes
    (out_dir / "baseline.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    return len(table)


def csv_files(target: Path) -> list[Path]:
    if target.is_file():
        return [target]
    found = sorted(target.glob("*/frames.csv")) + sorted(target.glob("frames*.csv"))
    return found


def label_for(path: Path) -> str:
    run = path.parent / "run.txt"
    if run.is_file():
        settings = ""
        for line in run.read_text(encoding="utf-8", errors="replace").splitlines():
            if line.startswith("set"):
                fields = (field.replace("LARP_", "COGNAC_", 1) if field.startswith("LARP_") else field
                          for field in line.split())
                keep = [field for field in fields if field.startswith(("COGNAC_RESOLUTION=", "COGNAC_UPSCALER_SCALE=",
                                                                   "COGNAC_FRAME_GENERATION="))]
                settings = " ".join(p.replace("COGNAC_", "").lower() for p in keep)
        return f"{path.parent.name} ({settings})" if settings else path.parent.name
    return path.name


def main(argv: list[str] | None = None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("target", type=Path, help="frames.csv, a run folder or logs/runs")
    parser.add_argument("--min-draws", type=int, default=3000, help="in-world frames: at least this many draws")
    parser.add_argument("--long", type=float, default=60.0, help="long frame threshold, ms")
    parser.add_argument("--long-list", type=int, default=0, help="print the N longest frames of each file")
    parser.add_argument("--markdown", action="store_true", help="print a Markdown table")
    parser.add_argument("--faults", action="store_true",
                        help="also read play.log: page-fault bursts and, with COGNAC_FAULT_SITES=1, the code behind them")
    parser.add_argument("--baseline-out", type=Path,
                        help="write baseline.csv and baseline.md by the acceptance method into this folder")
    parser.add_argument("--scenes", type=Path,
                        help='JSON with scene bounds in seconds of the log clock: {"<run>": {"centre": [210, 300]}}')
    parser.add_argument("--last", type=int, default=0, help="with a runs folder: only the N newest runs")
    args = parser.parse_args(argv)

    files = csv_files(args.target)
    if args.last > 0:
        runs = [path for path in files if path.name == "frames.csv"]
        files = runs[-args.last:] if runs else files
    if not files:
        print(f"no frames.csv under {args.target}", file=sys.stderr)
        return 1
    if args.baseline_out:
        bounds = {}
        if args.scenes:
            import json
            bounds = json.loads(args.scenes.read_text(encoding="utf-8"))
        written = write_baseline(files, args.baseline_out, args.min_draws, bounds)
        print(f"{written} scene rows -> {args.baseline_out / 'baseline.csv'} and baseline.md")
        return 0
    rows = []
    for path in files:
        try:
            result = analyse(read_frames(path), args.min_draws, args.long)
        except (OSError, csv.Error) as err:
            print(f"{path}: {err}", file=sys.stderr)
            continue
        rows.append((label_for(path), result, path))

    if args.markdown:
        print("| Run | Frames | FPS | Median ms | P95 ms | P99 ms | 1% low | 0.1% low | ≤40 ms | >60 ms | >100 ms |"
              " Long+PSO | Long+faults | GPU wait med ms |")
        print("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    for label, r, path in rows:
        if not r.get("frames"):
            if not args.markdown:
                print(f"{label}: no in-world frames (draws >= {args.min_draws})")
            continue
        if args.markdown:
            print(f"| {label} | {r['frames']} | {r['fps']:.2f} | {r['median']:.2f} | {r['p95']:.2f} | {r['p99']:.2f} |"
                  f" {r['low1']:.1f} | {r['low01']:.1f} | {r['budgets']['25 FPS']:.1f}% | {r['over60']} |"
                  f" {r['over100']} | {r['long_with_pipeline_wait']:.0f}% | {r['long_with_fault_burst']:.0f}% |"
                  f" {r['gpu_wait_median']:.2f} |")
            continue
        print(f"== {label}")
        print(f"   in-world frames {r['frames']}  draws median {r['draws_median']:.0f}")
        print(f"   FPS {r['fps']:.2f}  median {r['median']:.2f} ms  P95 {r['p95']:.2f}  P99 {r['p99']:.2f}")
        print(f"   1% low {r['low1']:.1f} FPS  0.1% low {r['low01']:.1f} FPS")
        print("   within budget: " + ", ".join(f"{k} {v:.1f}%" for k, v in r["budgets"].items()))
        print(f"   frames > 60 ms: {r['over60']}   > 100 ms: {r['over100']}")
        print(f"   CPU prep median {r['prep_median']:.2f} ms  GPU wait median {r['gpu_wait_median']:.2f} ms"
              f"  faults median {r['faults_median']:.0f}")
        if r["long"]:
            print(f"   long frames (>= {args.long:.0f} ms): {r['long']}: with pipeline wait {r['long_with_pipeline_wait']:.0f}%,"
                  f" shader translation {r['long_with_translation']:.0f}%, fault burst {r['long_with_fault_burst']:.0f}%,"
                  f" GPU wait > half {r['long_with_gpu_wait']:.0f}%, CPU prep > half {r['long_with_prep']:.0f}%")
        src = fault_sources(path.parent / "play.log") if args.faults else None
        if src:
            print_fault_sources(src)
        for f in r["long_list"][: args.long_list]:
            print(f"     frame {f.index}: {f.interval_ms:.1f} ms draws {f.draws} pso {f.pipeline_wait_ms:.1f} ms"
                  f" prep {f.prep_ms:.1f} gpu {f.gpu_wait_ms:.1f} faults {f.faults} translated {f.translated}"
                  + "".join(f" {k} {v:.0f}" for k, v in f.extra.items() if v))
    return 0


if __name__ == "__main__":
    sys.exit(main())
