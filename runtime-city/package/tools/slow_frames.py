#!/usr/bin/env python3
"""What the frames of a run were like and what stood behind its slow ones.

    python slow_frames.py [RUN ...]        folders of logs\\runs with frames.csv and play.log; without any, the newest
    python slow_frames.py --all            every run of logs\\runs, one line each
    ... --frames N                         that many of the worst single frames with all there is on them (15)
    ... --out FILE                         also written there (UTF-8, Markdown)

Only frames of the world count: 1000 draws and more, and no longer than a second (a load is no frame of play). Every
figure is of the title's own frames; nothing generated is counted.

A frame over 50 ms is one of two things. In a heavy stretch its neighbours are as slow: that is the scene, and what
holds it is said by the runtime's "state now" line of those seconds (since 1.4.2.1). A spike is slower than its
neighbours by half and more: its cause is looked for in what the runtime measured in that very frame, and is named only
where that explains half of the time lost; UNKNOWN otherwise. The runtime does not measure waits for locks, the title's
own long work, nor descriptor making one by one: such spikes are among the UNKNOWN, and are not guessed at. Since 1.4.2.3
frames.csv has the times at which the title's threads came to each step of a frame; an UNKNOWN spike is then said to be
of the thread that was late (TITLE_UPDATE, TITLE_RENDER) or of the sending (SUBMISSION), which names a place, not a reason.
"""
import argparse
import csv
import datetime as dt
import math
import re
import statistics as st
import sys
from bisect import bisect_left, bisect_right
from collections import Counter
from pathlib import Path

WORLD_DRAWS = 1000
OVER = (33.4, 40, 50, 66, 80, 100, 150, 250)
SLOW = 50.0
SPIKE = 1.5             # times the median of the frames around it
AROUND = 15             # frames to each side
FAULT_US = 2.7          # one page fault, as measured in runs of the city
GOALS = (("средний кадр, мс", 33.34, "le"), ("медиана, мс", 33.34, "le"), ("P95, мс", 40, "le"), ("P99, мс", 50, "le"),
         ("1% low, FPS", 22, "ge"), ("0.1% low, FPS", 18, "ge"))
SCENES = (("лёгкая, до 2000 вызовов", 1000, 2000), ("обычная, 2000-3500", 2000, 3500),
          ("тяжёлая, 3500-4900", 3500, 4900), ("очень тяжёлая, от 4900", 4900, 10 ** 9))
COLUMNS = ("draws", "pipeline_wait_us", "pipelines_in_play", "prep_us", "gpu_wait_us", "dropped", "translated", "present_us",
           "faults", "remapped", "title_wait_us", "pc_made_kb", "guard_faults", "layer_big_kb", "title_commit_kb",
           "title_heap_kb", "first_binds")
# When the title's threads came to each step of a frame (`crate::framechain`, since 1.4.2.3).
CHAIN = ("tick_at_us", "built_at_us", "tick_end_at_us", "posted_at_us", "origin_at_us", "first_send_at_us", "last_send_at_us",
         "cap_wait_us", "tick_sleep_us", "dry_sends")
# How the run stood at each present (since 1.4.2.8; None in an older file).
STATE_COLUMNS = ("card_idle_us", "vram_mb", "vram_budget_mb", "ram_mb", "step")
STAGES = ("ждёт новый кадр от потоков игры", "ограничитель кадров", "от начала кадра до первой отправки",
          "от первой отправки до последней", "от последней отправки до показа")
THREADS = re.compile(r"threads now, ms of a processor a frame: (.*); all \d+ together ([\d.]+) processors")
# What the card chose between the forms of a program (`COGNAC_AUTO_FORMS=1`).
FORM = re.compile(r'program forms: (.*?) program=([0-9a-f]{16}) form="?([\w-]+)"? ms_before=([\d.]+) ms_with=([\d.]+)')
STAMP = re.compile(r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d+)Z")


def percentile(ordered, part):
    return ordered[max(0, min(len(ordered), math.ceil(len(ordered) * part)) - 1)]


def seconds(text):
    return dt.datetime.fromisoformat(text[:26]).replace(tzinfo=dt.timezone.utc).timestamp()


def frames_of(path):
    out = []
    with open(path, encoding="utf-8", errors="replace", newline="") as f:
        for row in csv.DictReader(f):
            try:
                one = {key: int(row.get(key) or 0) for key in COLUMNS}
                one.update(frame=int(row["frame"]), t=int(row["t_us"]) / 1e6, ms=int(row["interval_us"]) / 1000)
                one.update({key: int(row[key]) if row.get(key) else None for key in (*CHAIN, *STATE_COLUMNS)})
            except (KeyError, TypeError, ValueError):
                continue                    # the first line has no interval; the last may be cut
            out.append(one)
    return out


def log_of(path, frames):
    """The run's log beside its frames: the state lines, the hitches and the slow reads, by the frames' own clock."""
    out = {"states": [], "hitches": {}, "disk": [], "forms": [], "threads": [], "build": None}
    if not path.is_file():
        return out
    by_frame = {f["frame"]: f["t"] for f in frames}
    timed, offsets = [], []
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        line = re.sub(r"\x1b\[[0-9;]*m", "", line)
        build = re.search(r"\b(v\d+\.\d+\.\d+\.\d+)", line) if out["build"] is None else None
        if build:
            out["build"] = build.group(1)
        stamp = STAMP.search(line)
        if not stamp:
            continue
        at = seconds(stamp.group(1))
        form = FORM.search(line)
        if form:
            out["forms"].append((*form.groups()[:3], float(form.group(4)), float(form.group(5))))
        hitch = re.search(r"stall: a hitch: no frame begun for (\d+) ms \(frame (\d+);[^)]*\);? ?(.*)", line)
        if hitch:
            frame = int(hitch.group(2))
            out["hitches"][frame] = hitch.group(3)
            if frame in by_frame:           # written that long after the frame's present
                offsets.append(at - int(hitch.group(1)) / 1000 - by_frame[frame])
        state = re.search(r"state now: (.*)", line)
        if state:
            timed.append(("states", at, dict(p.split("=", 1) for p in state.group(1).split() if "=" in p)))
        threads = THREADS.search(line)
        if threads:
            named = {name: float(ms) for name, ms in (p.rsplit(" ", 1) for p in threads.group(1).split(", "))}
            timed.append(("threads", at, (named, float(threads.group(2)))))
        read = re.search(r"storage worker slow (?:file read: \d+ B in|request: .*? service) (\d+) us", line)
        if read:
            timed.append(("disk", at, int(read.group(1)) / 1000))
    if offsets:
        offset = st.median(offsets)
        for kind, at, what in timed:
            out[kind].append((at - offset, what))
    return out


def state_at(log, t):
    """The state line of the seconds `t` is in: the first one written after it."""
    at = bisect_left([s[0] for s in log["states"]], t)
    return log["states"][at][1] if at < len(log["states"]) and log["states"][at][0] - t < 30 else {}


def number(text):
    return float(text) if re.fullmatch(r"\d+(\.\d+)?", str(text)) else None


def scene_cause(state):
    """What holds a heavy stretch, by the runtime's own line."""
    if not state:
        return "нет данных о сцене (лог до 1.4.2.1)"
    used, budget = number(state.get("vram_mb")), number(state.get("vram_budget_mb"))
    if used and budget and used > budget:
        return "VRAM_RESIDENCY"
    if state.get("limit") == "gpu":
        hot = "limit" in state.get("gpu_held", "") and "power" not in state["gpu_held"] or "slowdown" in state.get("gpu_held", "")
        return "GPU_WAIT, карта сбрасывает частоту от нагрева" if hot else "GPU_WAIT"
    return {"cpu": "CPU_WAIT", "cap": "ограничитель кадров"}.get(state.get("limit"), "UNKNOWN")


def stages(f):
    """The frame from present to present as the thread that sends it spent it, in ms by `STAGES`; None where unknown."""
    end = f["t"] * 1e6
    start = end - f["ms"] * 1000
    origin, first, last = (f.get(key) for key in ("origin_at_us", "first_send_at_us", "last_send_at_us"))
    if None in (origin, first, last) or not start - 5 <= origin <= first <= last <= end + 5:
        return None
    cap = min(f["cap_wait_us"] or 0, max(origin - start, 0))
    return [max(us, 0) / 1000 for us in (origin - start - cap, cap, first - origin, last - first, end - last)]


def late_thread(f, usual):
    """The thread behind a spike nothing else explains, by where the frame lost at least half of its time."""
    spent = stages(f)
    if not spent or not usual:
        return None
    over = [a - b for a, b in zip(spent, usual)]
    at = max(range(len(over)), key=over.__getitem__)
    if over[at] < 0.5 * (sum(spent) - sum(usual)) or at == 1:
        return None
    if at:
        return "SUBMISSION"
    # The update thread hands the frame over (`built`) before the render thread begins it: was that late already?
    built = f["built_at_us"]
    return "TITLE_UPDATE" if built is not None and built - (f["t"] * 1e6 - f["ms"] * 1000) >= 500 * over[0] else "TITLE_RENDER"


def spike_cause(f, usual, log):
    """(cause, the share of the lost time it explains) of a single slow frame."""
    lost = max(f["ms"] - usual["ms"], 0.1)
    over = lambda key: max(f[key] - usual[key], 0)
    faults = over("faults") * FAULT_US / 1000
    held = {
        "PIPELINE_COMPILATION": over("pipeline_wait_us") / 1000,
        "GPU_WAIT": max(over("gpu_wait_us"), over("title_wait_us")) / 1000,
        "RESOURCE_UPLOAD": over("prep_us") / 1000,
        "PRESENT_WAIT": over("present_us") / 1000,
        "PAGE_FAULT": faults,
    }
    cause = max(held, key=held.get)
    share = min(held[cause] / lost, 1.0)
    if share < 0.5:
        # Reads that were served in the frame, where nothing measured in the frame itself explains it.
        ats = [d[0] for d in log["disk"]]
        reads = [d[1] for d in log["disk"][bisect_left(ats, f["t"] - f["ms"] / 1000):bisect_right(ats, f["t"] + 0.02)]]
        if reads and max(reads) >= 0.5 * lost:
            return "DISK_IO", min(max(reads) / lost, 1.0)
        return "UNKNOWN", share
    if cause == "PIPELINE_COMPILATION" and f["translated"]:
        cause = "SHADER_TRANSLATION"
    if cause == "PAGE_FAULT" and f["pc_made_kb"] * 1.0 >= 0.5 * over("faults") * 4:
        cause = "HEAP_ALLOCATION"
    return cause, share


def beat(ms):
    """The strongest regular beat of the frame times: (every how many frames, how much of the swing it is)."""
    flat = [m - st.median(ms[max(0, i - AROUND):i + AROUND + 1]) for i, m in enumerate(ms)]
    cut = 3 * (st.median(map(abs, flat)) or 0.1) + 5
    flat = [max(-cut, min(cut, x)) for x in flat]       # a few long stops are no beat
    whole = sum(x * x for x in flat) or 1
    found = [(sum(a * b for a, b in zip(flat, flat[lag:])) / whole, lag) for lag in range(2, min(121, len(flat) // 4))]
    # of a beat and its multiples the shortest that is nearly as strong
    best = max(found, default=(0, 0))[0]
    return next(((lag, share) for share, lag in found if share >= 0.9 * best), (0, 0)) if best > 0.1 else (0, best)


def correlation(a, b):
    try:
        return st.correlation(a, b)
    except st.StatisticsError:
        return 0.0


def analyse(folder):
    folder = Path(folder)
    every = frames_of(folder / "frames.csv")
    log = log_of(folder / "play.log", every)
    world = [f for f in every if f["draws"] >= WORLD_DRAWS and 0 < f["ms"] <= 1000]
    # (left out of the figures, so that one load does not decide the averages; said on their own, `stops`)
    stopped = [f for f in every if f["draws"] >= WORLD_DRAWS and f["ms"] > 1000]
    out = {"name": folder.name, "frames": world, "log": log, "stopped": stopped}
    if len(world) < 100:
        return out
    ms = [f["ms"] for f in world]
    ordered = sorted(ms)
    low = lambda part: 1000 / st.fmean(ordered[-max(1, int(len(ordered) * part)):])
    out["figures"] = {
        "кадров": len(ms), "средний FPS": 1000 / st.fmean(ms), "средний кадр, мс": st.fmean(ms), "медиана, мс": st.median(ms),
        **{f"P{p}, мс": percentile(ordered, float(p) / 100) for p in ("1", "5", "10", "90", "95", "99", "99.9")},
        "1% low, FPS": low(0.01), "0.1% low, FPS": low(0.001), "разброс, мс": st.pstdev(ms),
    }
    out["over"] = {limit: sum(m > limit for m in ms) for limit in OVER}
    slow, spikes, scenes, streak, streaks = [], Counter(), Counter(), 0, []
    lost_by = Counter()
    for i, f in enumerate(world):
        if f["ms"] <= SLOW:
            streaks.append(streak) if streak else None
            streak = 0
            continue
        streak += 1
        near = world[max(0, i - AROUND):i] + world[i + 1:i + 1 + AROUND]
        usual = {key: st.median(n[key] for n in near) for key in ("ms", *COLUMNS)}
        if f["ms"] >= SPIKE * usual["ms"]:
            cause, share = spike_cause(f, usual, log)
            if cause == "UNKNOWN":
                known = [s for s in map(stages, near) if s]
                cause = late_thread(f, [st.median(s) for s in zip(*known)] if known else None) or cause
            spikes[cause] += 1
            lost_by[cause] += f["ms"] - usual["ms"]
            slow.append({**f, "usual": usual, "cause": cause, "share": share, "hitch": log["hitches"].get(f["frame"] - 1)
                         or log["hitches"].get(f["frame"])})
        else:
            scenes[scene_cause(state_at(log, f["t"]))] += 1
    streaks.append(streak) if streak else None
    out.update(spikes=spikes, scenes=scenes, slow=slow, lost=lost_by, streaks=streaks, beat=beat(ms))
    out["tied"] = sorted(((correlation(ms, [f[key] for f in world]), key) for key in COLUMNS if any(f[key] for f in world)),
                         key=lambda c: -abs(c[0]))
    return out


def table(heads, rows):
    return ["| " + " | ".join(map(str, heads)) + " |", "|" + "---|" * len(heads)] + ["| " + " | ".join(map(str, r)) + " |" for r in rows]


def chain(world):
    """Which of the title's threads the frames waited for."""
    lines, rows = [], []
    for name, least, most in SCENES:
        part = [(f, s) for f in world if least <= f["draws"] < most and (s := stages(f))]
        if len(part) < 30:
            continue
        start = lambda f: f["t"] * 1e6 - f["ms"] * 1000
        waited = [f for f, _ in part if f["posted_at_us"] is not None and f["posted_at_us"] > start(f) and f["posted_at_us"] <= f["origin_at_us"]]
        update = [f for f in waited if f["built_at_us"] is not None and f["built_at_us"] > start(f)]
        gone = lambda a, b: [(f[b] - f[a]) / 1000 for f, _ in part if None not in (f[a], f[b]) and f[b] >= f[a]]
        mid = lambda values: f"{st.median(values):.1f}" if values else "—"
        rows.append((name, len(part), *(f"{st.fmean(s[n] for _, s in part):.1f}" for n in range(len(STAGES))),
                     f"{100 * len(waited) / len(part):.0f}%", f"{100 * len(update) / len(part):.0f}%",
                     f"{100 * sum((f['dry_sends'] or 0) > 0 for f, _ in part) / len(part):.0f}%",
                     mid(gone("tick_at_us", "built_at_us")), mid(gone("built_at_us", "tick_end_at_us"))))
    if rows:
        lines += ["Путь кадра в потоке отправки, в среднем мс от показа до показа, и кого он ждал:", ""]
        lines += table(("Сцена", "Кадров", *STAGES, "ждал поток рендера, кадров", "а тот поток обновления, кадров",
                        "видеокарта оставалась без работы, кадров", "обновление до передачи кадра, медиана", "и после неё"), rows) + [""]
    return lines


def threads(log, world):
    """The busiest threads over the play, and what DLSS said of its history."""
    first, last = world[0]["t"], world[-1]["t"] + 6
    seen = [t for at, t in log["threads"] if first <= at <= last]
    lines = []
    if seen:
        names = Counter()
        for named, _ in seen:
            names.update(named)
        lines += ["Самые занятые потоки, мс процессора на кадр: " + ", ".join(f"{n} {ms / len(seen):.1f}" for n, ms in names.most_common(8))
                  + f"; все вместе {st.fmean(s for _, s in seen):.1f} ядра.", ""]
    states = [s for at, s in log["states"] if first <= at <= last]
    runs, resets = (sum(int(number(s.get(key)) or 0) for s in states) for key in ("dlss_runs", "dlss_resets"))
    if runs:
        lines += [f"DLSS: {runs} проходов, из них без истории прошлых кадров {resets} ({100 * resets / runs:.1f}%).", ""]
    return lines


def forms(tried):
    """The verdicts of the run: a program's forms are measured by turns in the same frames, so the times compare."""
    if not tried:
        return []
    won = [f for f in tried if "stays" in f[0] and "faster" in f[0]]
    lines = [f"Формы программ: карта сравнила {len(tried)}, быстрее оказались {len(won)}, вместе "
             f"{sum(f[3] - f[4] for f in won):.2f} мс на кадр (в сценах, где их меряли).", ""]
    if won:
        lines += table(("Программа", "Форма", "Было, мс", "Стало, мс"), [
            (f[1], f[2], f"{f[3]:.3f}", f"{f[4]:.3f}") for f in sorted(won, key=lambda f: f[4] - f[3])[:20]]) + [""]
    return lines


def stops(run):
    """The frames over a second, which the figures leave out."""
    if not run["stopped"]:
        return []
    ms = [f["ms"] for f in (*run["frames"], *run["stopped"])]
    rows = [(f["frame"], f"{f['t']:.1f}", f"{f['ms'] / 1000:.1f}", f"{f['title_wait_us'] / 1e6:.1f}", f["faults"]) for f in run["stopped"]]
    return [f"**Остановки дольше секунды: {len(rows)}.** В таблицах их нет; вместе с ними средний FPS {1000 / st.fmean(ms):.1f}.", "",
            *table(("Кадр", "Секунда", "Длилась, с", "Игра ждала карту, с", "Обращений к новой памяти"), rows), ""]


def report(run, worst):
    lines = [f"## {run['name']}", ""]
    if "figures" not in run:
        return lines + [f"Кадров игрового мира: {len(run['frames'])}. Для оценки мало.", "", *stops(run)]
    fig, world = run["figures"], run["frames"]
    lines += [f"Сборка: {run['log']['build'] or '—'}. Все числа измерены в этом запуске, только собственные кадры игры.", ""]
    lines += table(("Показатель", "Значение"), [(k, f"{v:.1f}" if isinstance(v, float) else v) for k, v in fig.items()]) + [""]
    lines += table(("Цель", "Нужно", "Есть", ""), [
        (name, f"{'≤' if way == 'le' else '≥'} {goal:g}", f"{fig[name]:.1f}",
         "да" if (fig[name] <= goal if way == "le" else fig[name] >= goal) else "нет") for name, goal, way in GOALS]) + [""]
    lines += table(("Дольше, мс", *run["over"]), [("кадров", *run["over"].values()),
                   ("доля, %", *(f"{100 * n / fig['кадров']:.1f}" for n in run["over"].values()))]) + [""]
    lines += stops(run)
    rows = []
    for name, least, most in SCENES:
        part = sorted(f["ms"] for f in world if least <= f["draws"] < most)
        if len(part) >= 30:
            rows.append((name, len(part), f"{1000 / st.fmean(part):.1f}", f"{st.median(part):.1f}", f"{percentile(part, 0.95):.1f}"))
    lines += table(("Сцена", "Кадров", "Средний FPS", "Медиана, мс", "P95, мс"), rows) + [""]
    if run["scenes"]:
        lines += ["Кадры дольше 50 мс, где соседние такие же (тяжёлая сцена):", ""]
        lines += table(("Что держит", "Кадров"), run["scenes"].most_common()) + [""]
    if run["spikes"]:
        lines += ["Одиночные рывки (в полтора раза дольше соседних и больше 50 мс):", ""]
        lines += table(("Причина", "Рывков", "Потеряно, мс"),
                       [(c, n, f"{run['lost'][c]:.0f}") for c, n in run["spikes"].most_common()]) + [""]
    if run["streaks"]:
        lines.append(f"Серий кадров дольше 50 мс: {len(run['streaks'])}, самая длинная {max(run['streaks'])} кадров.")
    every, share = run["beat"]
    lines.append(f"Регулярный ритм: каждый {every}-й кадр, {100 * share:.0f}% размаха." if every else "Регулярного ритма рывков нет.")
    lines += ["Связь длины кадра с измерениями: " + ", ".join(f"{key} {c:+.2f}" for c, key in run["tied"][:6]) + ".", ""]
    lines += chain(world) + threads(run["log"], world) + forms(run["log"]["forms"])
    if run["slow"] and worst:
        rows = []
        for f in sorted(run["slow"], key=lambda f: -f["ms"])[:worst]:
            what = ", ".join(f"{key}={f[key]}" for key in COLUMNS[1:] if f[key] > 2 * f["usual"][key] and f[key] > 50) or "—"
            rows.append((f["frame"], f"{f['t']:.1f}", f"{f['ms']:.0f}", f"{f['usual']['ms']:.0f}", f["draws"], f["cause"],
                         f"{100 * f['share']:.0f}%", what + (f"; {f['hitch'][:90]}" if f["hitch"] else "")))
        lines += table(("Кадр", "Секунда", "мс", "обычно", "вызовов", "Причина", "объясняет", "Что было выше обычного"), rows) + [""]
    return lines


def main():
    here = Path(__file__).resolve().parents[1] / "logs" / "runs"
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("runs", nargs="*")
    ask.add_argument("--all", action="store_true")
    ask.add_argument("--frames", type=int, default=15)
    ask.add_argument("--out")
    asked = ask.parse_args()
    folders = [p if (p := Path(r)).is_dir() else here / r for r in asked.runs]
    if not folders:
        folders = sorted((p for p in here.glob("*") if (p / "frames.csv").is_file()), key=lambda p: p.name)
        folders = folders if asked.all else folders[-1:]
    if not folders:
        sys.exit(f"No runs in {here}")
    runs = [analyse(f) for f in folders]
    if asked.all:
        keys = ("кадров", "средний FPS", "медиана, мс", "P95, мс", "P99, мс", "1% low, FPS")
        lines = table(("Запуск", *keys, "рывков"), [(r["name"], *(f"{r['figures'][k]:.1f}" if k != "кадров" else r["figures"][k] for k in keys),
                      sum(r["spikes"].values())) for r in runs if "figures" in r])
    else:
        lines = [line for r in runs for line in report(r, asked.frames)]
    text = "\n".join(lines) + "\n"
    sys.stdout.reconfigure(encoding="utf-8")
    print(text)
    if asked.out:
        Path(asked.out).write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
