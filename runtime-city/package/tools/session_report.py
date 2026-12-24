#!/usr/bin/env python3
"""Runs of the game side by side, from what the runtime wrote while it was played.

    python session_report.py BEFORE AFTER          two folders of logs\\runs: Before | After | Difference
    python session_report.py --rtnr [RUNS]         the newest RTNR-A .. RTNR-D of logs\\runs (bin\\Compare-RT-NR.ps1),
                                                   and what ray tracing and neural rendering cost in them
    ... --out FILE                                 also written there (UTF-8, Markdown)

Only frames of the world count: 1000 draws and more, and no longer than a second (a load is no frame of play). Every
figure is of the title's own frames; nothing generated is counted. The card's time is the runtime's own measure
("state now", since 1.4.2.1) or, for an older run, the card's busy share of the frame: marked with ~. What a run did
not write is a dash. Two runs compare only when the same place was played in both.
"""
import argparse
import csv
import math
import re
import statistics as st
import sys
from pathlib import Path

WORLD_DRAWS = 1000
DASH = "—"


def percentile(ordered, part):
    return ordered[max(0, math.ceil(len(ordered) * part) - 1)]


def read(folder):
    folder = Path(folder)
    out = {"name": folder.name, "notes": []}
    rows = []
    with open(folder / "frames.csv", encoding="utf-8", errors="replace", newline="") as f:
        for row in csv.DictReader(f):
            try:
                ms, draws = int(row["interval_us"]) / 1000, int(row["draws"])
                rows.append((ms, int(row["faults"] or 0))) if draws >= WORLD_DRAWS and 0 < ms <= 1000 else None
            except (KeyError, TypeError, ValueError):
                continue            # the last line of a run that was ended while it was written
    if len(rows) < 100:
        raise SystemExit(f"{folder.name}: {len(rows)} frames of the world, too few to compare")
    ms = sorted(r[0] for r in rows)
    worst = ms[-math.ceil(len(ms) / 100):]
    out.update(frames=len(ms), seconds=sum(ms) / 1000, fps=1000 / st.fmean(ms), median=st.median(ms),
               p95=percentile(ms, .95), p99=percentile(ms, .99), low1=1000 / st.fmean(worst),
               over50=sum(v > 50 for v in ms), over100=sum(v > 100 for v in ms),
               share50=100 * sum(v > 50 for v in ms) / len(ms), faults=st.fmean(r[1] for r in rows))
    log = re.sub(r"\x1b\[[0-9;]*m", "", (folder / "play.log").read_text(encoding="utf-8", errors="replace"))
    states, rates, draws = [], [], 0
    memory, sets, commits = [], [], []
    for line in log.splitlines():
        found = re.search(r"state now: (.*)", line)
        if found:
            said = dict(p.split("=", 1) for p in found.group(1).split() if "=" in p)
            if number(said.get("draws")) and number(said["draws"]) >= WORLD_DRAWS:
                states.append(said)
        found = re.search(r"([\d.]+) fps, ([\d.]+) ms/frame .*?, (\d+) draws/frame.*?card about (\d+)% busy", line)
        if found:
            draws = int(found.group(3))
            if draws >= WORLD_DRAWS:
                rates.append((float(found.group(2)), int(found.group(4))))
        found = re.search(r"the card's own in use (\d+) MB of a budget", line)
        if found and draws >= WORLD_DRAWS:
            memory.append(int(found.group(1)))
        found = re.search(r"the working set [+-]?\d+ MB to (\d+) MB, the private commit [+-]?\d+ MB to (\d+) MB", line)
        if found:
            sets.append(int(found.group(1)))
            commits.append(int(found.group(2)))
    many = lambda key: [number(s.get(key)) for s in states if number(s.get(key)) is not None]
    out["gpu"] = st.median(many("gpu_ms")) if many("gpu_ms") else None
    if out["gpu"] is None and rates:
        out["gpu"] = st.median(m * busy / 100 for m, busy in rates)
        out["gpu_about"] = True
    out["cpu"] = st.median(many("cpu_ms")) if many("cpu_ms") else None
    out["busy"] = st.fmean(busy for _ms, busy in rates) if rates else None
    out["vram"] = st.median(memory) if memory else None
    out["vram_peak"] = max(memory) if memory else None
    out["ram"] = max(many("ram_mb") or sets, default=None)
    out["commit"] = max(many("commit_mb") or commits, default=None)
    limits = [s.get("limit") for s in states if s.get("limit") in ("gpu", "cpu", "cap")]
    out["limit"] = st.mode(limits) if limits else None
    switches = re.search(r"^set\s+(.*)$", (folder / "run.txt").read_text(encoding="utf-8", errors="replace"), re.M) \
        if (folder / "run.txt").is_file() else None
    out["set"] = dict(p.split("=", 1) for p in switches.group(1).split() if "=" in p) if switches else {}
    return out


def number(text):
    return float(text) if text and re.fullmatch(r"\d+(\.\d+)?", text) else None


# (label, key, decimals, unit, a larger number is better: None for neither)
ROWS = (
    ("Средний реальный FPS", "fps", 1, "", True), ("Медиана времени кадра", "median", 1, " мс", False),
    ("P95", "p95", 1, " мс", False), ("P99", "p99", 1, " мс", False), ("1% Low", "low1", 1, " FPS", True),
    ("CPU frametime (самый занятый поток)", "cpu", 1, " мс", False), ("GPU frametime", "gpu", 1, " мс", False),
    ("Загрузка GPU", "busy", 0, " %", None), ("RAM Working Set, максимум", "ram", 0, " МБ", False),
    ("Commit, максимум", "commit", 0, " МБ", False), ("VRAM, медиана", "vram", 0, " МБ", False),
    ("VRAM, максимум", "vram_peak", 0, " МБ", False), ("Page faults на кадр", "faults", 0, "", False),
    ("Кадры дольше 50 мс", "share50", 1, " %", False), ("Кадры дольше 100 мс, штук", "over100", 0, "", False),
    ("Кадров в замере", "frames", 0, "", None),
)


def show(run, key, digits, unit):
    value = run.get(key)
    if value is None:
        return DASH
    return ("~" if key == "gpu" and run.get("gpu_about") else "") + f"{value:.{digits}f}".replace(".", ",") + unit


def table(runs, heads, difference):
    lines = ["| Показатель | " + " | ".join(heads) + (" | Разница |" if difference else " |"),
             "|---|" + "---:|" * (len(heads) + bool(difference))]
    for label, key, digits, unit, better in ROWS:
        cells = [show(run, key, digits, unit) for run in runs]
        if difference:
            a, b = runs[0].get(key), runs[1].get(key)
            if a is None or b is None or better is None:
                cells.append(DASH)
            else:
                cells.append(f"{b - a:+.{digits}f}".replace(".", ",") + unit + (f" ({(b - a) / a * 100:+.0f} %)" if a else ""))
        lines.append(f"| {label} | " + " | ".join(cells) + " |")
    return lines


def switches(a, b):
    keys = sorted(k for k in set(a["set"]) | set(b["set"]) if a["set"].get(k) != b["set"].get(k))
    return [f"{k.removeprefix('COGNAC_')}: {a['set'].get(k, DASH)} → {b['set'].get(k, DASH)}" for k in keys]


def rtnr(runs_dir):
    names = {"A": "A: RT + NR", "B": "B: RT", "C": "C: NR", "D": "D: ничего"}
    runs = {}
    for case in names:
        found = sorted(p for p in Path(runs_dir).glob(f"*_RTNR-{case}") if (p / "frames.csv").is_file())
        if found:
            runs[case] = read(found[-1])
    if len(runs) < 2:
        raise SystemExit("Нужны хотя бы два прогона RTNR-A … RTNR-D (runtime\\tools\\ab).")
    lines = ["# DLSS × трассировка × Neural Rendering", ""]
    lines += [f"- {names[c]} — {r['name']}, {r['seconds']:.0f} с игры" for c, r in runs.items()] + [""]
    lines += table(list(runs.values()), [names[c] for c in runs], False) + [""]
    costs = [("Трассировка (тени от солнца и отражения), с NR", "A", "C"), ("Трассировка, без NR", "B", "D"),
             ("Neural Rendering, с трассировкой", "A", "B"), ("Neural Rendering, без трассировки", "C", "D")]
    lines += ["| Стоимость | GPU на кадр | Медиана кадра | VRAM |", "|---|---:|---:|---:|"]
    for label, on, off in costs:
        if on in runs and off in runs:
            d = lambda key: None if runs[on].get(key) is None or runs[off].get(key) is None else runs[on][key] - runs[off][key]
            say = lambda v, u, n=1: DASH if v is None else f"{v:+.{n}f}".replace(".", ",") + u
            lines.append(f"| {label} | {say(d('gpu'), ' мс')} | {say(d('median'), ' мс')} | {say(d('vram'), ' МБ', 0)} |")
    return lines


def main():
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("runs", nargs="*")
    ask.add_argument("--rtnr", action="store_true")
    ask.add_argument("--out")
    asked = ask.parse_args()
    if asked.rtnr:
        lines = rtnr(asked.runs[0] if asked.runs else Path(__file__).resolve().parent.parent / "logs" / "runs")
    elif len(asked.runs) == 2:
        a, b = map(read, asked.runs)
        lines = ["# До и после", "", f"- До: {a['name']}, {a['seconds']:.0f} с игры", f"- После: {b['name']}, {b['seconds']:.0f} с игры", ""]
        lines += table([a, b], ["До", "После"], True)
        other = switches(a, b)
        lines += ["", "Настройки, которые различались: " + ("; ".join(other) if other else "нет") + "."]
    else:
        ask.error("two runs, or --rtnr")
    text = "\n".join(lines) + "\n"
    print(text)
    if asked.out:
        Path(asked.out).write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
