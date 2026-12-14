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
                extra={k: _num(row, k) for k in ("title_commit_kb", "title_heap_kb", "layer_big_kb", "pc_made_kb",
                                                 "guard_faults", "first_binds", "remapped", "title_wait_us")
                       if k in row},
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
    args = parser.parse_args(argv)

    files = csv_files(args.target)
    if not files:
        print(f"no frames.csv under {args.target}", file=sys.stderr)
        return 1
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
