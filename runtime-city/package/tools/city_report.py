#!/usr/bin/env python3
"""Drives through the city, side by side, and what single options cost there.

    python city_report.py [RUN ...]        folders of logs\\runs; without any, every run labelled CITY-...
    python city_report.py --options RUN    the options bin\\City-Benchmark.ps1 -Compare switched in that run
    ... --from SECOND --to SECOND          only that part of the run (seconds of frames.csv)
    ... --least N                          only frames of N draws and more (a drive in the centre has 5000-11000)
    ... --out FILE                         also written there (UTF-8, Markdown)

Only the title's own frames are counted, never generated ones. A frame counts from 2500 draws on, which leaves menus and
most interiors out, and only below a second (a load). The first pass after a start of the PC reads from the disk and is
the cold one: compare cold with cold and warm with warm, on the same route, in the same weather.
"""
import argparse
import re
import statistics as st
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import slow_frames  # noqa: E402

CITY_DRAWS = 2500
GOALS = (("P50", 50), ("P95", 55), ("P99", 65))
# City Stable 25 (1.4.2.8): 40 to 43.48 ms a frame, 23 to 25 frames a second.
GOALS_25 = (("P50", 41.67), ("P95", 43.48), ("P99", 50))
WINDOW_S = 300
SETTLE = 14             # frames after a change that belong to neither side
STATE = re.compile(r"(\w+)=(\S+)")
QUALITY = re.compile(r"quality: the city profile's step.*?\bto=(\d)|\bto=(\d).*quality: the city profile's step")
STEP = re.compile(r"input script: frame (\d+), ([\d.]+) s: set (\S+) (.+)")


def drive(folder, start=None, end=None, least=CITY_DRAWS):
    return [f for f in slow_frames.frames_of(Path(folder) / "frames.csv")
            if f["draws"] >= least and 0 < f["ms"] <= 1000 and (start is None or f["t"] >= start) and (end is None or f["t"] <= end)]


def goals_of(name):
    """(what the profile of a run promises, its goals in ms), by the run's label."""
    return ("25", GOALS_25) if "Stable25" in name else ("20", GOALS)


def figures(frames):
    ms = sorted(f["ms"] for f in frames)
    part = lambda p: slow_frames.percentile(ms, p)
    low = lambda p: 1000 / st.fmean(ms[-max(1, int(len(ms) * p)):])
    return {"кадров": len(ms), "FPS": 1000 / st.fmean(ms), "1% low": low(0.01), "0.1% low": low(0.001),
            "P50": part(0.5), "P95": part(0.95), "P99": part(0.99), "макс.": ms[-1],
            **{f">{limit} мс": sum(m > limit for m in ms) for limit in (50, 60, 80, 100)},
            "вызовов": st.median(f["draws"] for f in frames)}


def beside(frames):
    """What the frames' own columns say since 1.4.2.8: the card's time of a frame (its interval less what the card
    stood with nothing to do), the memory in use at the most, and the share of the frames each step of quality had."""
    card = sorted(max(0.0, f["ms"] - f["card_idle_us"] / 1000) for f in frames if f["card_idle_us"] is not None)
    if not card:
        return None

    def most(key):
        return max((f[key] for f in frames if f[key] is not None), default=0)

    def grew(key):
        first, last = (st.median(f[key] or 0 for f in part) for part in (frames[:300], frames[-300:]))
        return f"{last - first:+.0f}"
    steps = defaultdict(int)
    for f in frames:
        steps[f["step"] or 0] += 1
    shares = ", ".join(f"{step}: {100 * n / len(frames):.0f} %" for step, n in sorted(steps.items()))
    return (f"{st.fmean(card):.1f}", f"{slow_frames.percentile(card, 0.5):.1f}", f"{slow_frames.percentile(card, 0.95):.1f}",
            f"{most('vram_mb')} из {most('vram_budget_mb')}", grew("vram_mb"), most("ram_mb"), grew("ram_mb"), shares)


def windows(frames):
    """The figures of every five minutes of driving: whether the last are as good as the first."""
    out, spent, part = [], 0.0, []
    for f in frames:
        spent += f["ms"] / 1000
        part.append(f)
        if spent >= WINDOW_S:
            out.append(figures(part))
            spent, part = 0.0, []
    return out


def cells(fig):
    return [f"{v:.1f}" if isinstance(v, float) else v for v in fig.values()]


def held(folder):
    """What the run's log says of the card, the processor and other programs while it drove (its "state now" lines, one
    every five seconds), the last step of quality taken and what the comparison of the driver's threads found."""
    log = Path(folder) / "play.log"
    states, step, threads = [], None, ""
    if not log.is_file():
        return None
    for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
        if "state now:" in line:
            state = dict(STATE.findall(re.sub(r"\x1b\[[0-9;]*m", "", line)))
            if state.get("draws", "").isdigit() and int(state["draws"]) >= CITY_DRAWS:
                states.append(state)
        elif "quality: the city profile's step" in line:
            found = QUALITY.search(re.sub(r"\x1b\[[0-9;]*m", "", line))
            step = max(step or 0, int(found[1] or found[2])) if found else step
        elif "driver threads: compared" in line:
            threads = re.sub(r"\x1b\[[0-9;]*m", "", line).split("driver threads: ", 1)[1]
    if not states:
        return None

    def mean(key):
        found = []
        for state in states:
            try:
                found.append(float(state[key]))
            except (KeyError, ValueError):
                pass
        return f"{st.fmean(found):.1f}" if found else "нет данных"
    hot = sum("temperature" in state.get("gpu_held", "") for state in states)
    return (mean("gpu_ms"), mean("cpu_ms"), mean("gpu_others_ms"), mean("gpu_mhz").split(".")[0], f"{100 * hot / len(states):.0f} %",
            step if step is not None else "–"), threads


def why(folders):
    found = [(Path(f).name, got) for f in folders if (got := held(f))]
    if not found:
        return []
    heads = ("Запуск", "карта, мс", "процессор, мс", "чужие программы на карте, мс", "МГц карты", "карта сбавляла от нагрева", "ступень")
    lines = ["## Что держало кадр", "", *slow_frames.table(heads, [(name, *cells) for name, (cells, _) in found]), ""]
    return lines + [f"{name}, потоки драйвера: {threads}" for name, (_, threads) in found if threads] + [""]


def report(folders, start, end, least):
    rows, more, stood = [], [], []
    for folder in folders:
        frames = drive(folder, start, end, least)
        name = Path(folder).name
        if len(frames) < 100:
            rows.append((name, len(frames), *["мало кадров"] + [""] * 11, ""))
            continue
        fig = figures(frames)
        rate, goals = goals_of(name)
        missed = [f"{key} {fig[key]:.8g} > {goal:g}" for key, goal in goals if fig[key] > goal]
        rows.append((name, *cells(fig), f"цели {rate} FPS выполнены" if not missed else "нет: " + ", ".join(missed)))
        if (state := beside(frames)):
            stood.append((name, *state))
        parts = windows(frames)
        if len(parts) > 1:
            more += [f"{name}, по пять минут езды:", ""]
            more += slow_frames.table(("Минуты", *parts[0]), [(f"{5 * i}–{5 * i + 5}", *cells(p)) for i, p in enumerate(parts)]) + [""]
    heads = ("Запуск", "кадров", "FPS", "1% low", "0.1% low", "P50", "P95", "P99", "макс.", ">50 мс", ">60 мс", ">80 мс", ">100 мс",
             "вызовов", "Цели P50 / P95 / P99: 41,67 / 43,48 / 50 мс у Stable 25, 50 / 55 / 65 у других")
    lines = ["## Поездки по городу, настоящие кадры игры", "", *slow_frames.table(heads, rows), "", *more, *why(folders)]
    if stood:
        heads = ("Запуск", "карта на кадр, мс", "её P50", "её P95", "видеопамять, МБ", "за поездку", "ОЗУ, МБ", "за поездку", "ступени качества")
        lines += ["## Карта и память по кадрам", "", *slow_frames.table(heads, stood), "",
                  "Время карты здесь: кадр без её простоя. Пока игру держит карта, оно равно кадру.", ""]
    return lines


def sides(folder):
    """{option: {value: [the median ms of each stretch it held]}} of the changes the run's log has."""
    folder = Path(folder)
    frames = {f["frame"]: f for f in slow_frames.frames_of(folder / "frames.csv")}
    steps = []
    for line in (folder / "play.log").read_text(encoding="utf-8", errors="replace").splitlines():
        found = STEP.search(re.sub(r"\x1b\[[0-9;]*m", "", line))
        if found:
            steps.append((int(found[1]), found[3], found[4].strip()))
    out = defaultdict(lambda: defaultdict(list))
    for (at, key, value), after in zip(steps, steps[1:]):
        held = [frames[n]["ms"] for n in range(at + SETTLE, after[0]) if n in frames and frames[n]["ms"] < 300 and frames[n]["draws"] >= CITY_DRAWS]
        if len(held) >= 12:
            out[key][value].append(st.median(held))
    return out


def options(folder):
    rows = []
    for key, values in sides(folder).items():
        if len(values) != 2:
            continue
        (a, first), (b, second) = values.items()
        # Turn by turn, so that a scene that slowly changes weighs on both alike.
        turns = [x - y for x, y in zip(first, second)]
        if len(turns) < 2:
            continue
        cost, spread = st.median(turns), max(turns) - min(turns)
        said = "меньше разброса" if abs(cost) < spread / 2 or min(turns) * max(turns) < 0 else f"{'дороже' if cost > 0 else 'дешевле'}: {a}"
        rows.append((abs(cost), (key, a, b, f"{st.median(first):.1f}", f"{st.median(second):.1f}", f"{cost:+.1f}", f"{spread:.1f}", len(turns), said)))
    rows.sort(key=lambda r: -r[0])
    heads = ("Настройка", "A", "B", "A, мс", "B, мс", "A − B, мс", "разброс", "смен", "Вывод")
    if not rows:
        return ["Сравнения настроек в этом запуске нет (или игра не стояла в городе)."]
    return [f"## Цена настроек: {Path(folder).name}", "", *slow_frames.table(heads, [r[1] for r in rows]), ""]


def main():
    here = Path(__file__).resolve().parents[1] / "logs" / "runs"
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("runs", nargs="*")
    ask.add_argument("--options", action="store_true")
    ask.add_argument("--from", dest="start", type=float)
    ask.add_argument("--to", dest="end", type=float)
    ask.add_argument("--least", type=int, default=CITY_DRAWS)
    ask.add_argument("--out")
    asked = ask.parse_args()
    folders = [p if (p := Path(r)).is_dir() else here / r for r in asked.runs]
    # (...-options draws with no cap and no steps: a comparison, never a drive.)
    folders = folders or sorted(p for p in here.glob("*_CITY-*") if (p / "frames.csv").is_file() and not p.name.endswith("-options"))
    if not folders:
        sys.exit(f"No drives in {here}: record one with bin\\City-Benchmark.ps1")
    if asked.options:
        lines = [line for f in folders for line in options(f)]
    else:
        lines = report(folders, asked.start, asked.end, asked.least)
    text = "\n".join(lines) + "\n"
    sys.stdout.reconfigure(encoding="utf-8")
    print(text)
    if asked.out:
        Path(asked.out).write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
