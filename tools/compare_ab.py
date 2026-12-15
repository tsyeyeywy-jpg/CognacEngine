#!/usr/bin/env python3
"""Compares two Cognac runtimes on the same route: A the one in use, B the candidate.

    python -I tools/compare_ab.py --a D:\\CognacEngine-3060 --b D:\\CognacEngine-3060-Optimized\\runtime
        [--order ABBA] [--label ab] [--out report.md]
    python -I tools/compare_ab.py --runs-a RUN [RUN ...] --runs-b RUN [RUN ...] [--out report.md]

The first form starts the game: once for each letter of --order, through that runtime's own bin\\launch.ps1 with the
settings of its cognac-settings.json. Drive the same route each time (same save, same time of day, 3 to 5 minutes) and
leave the game; the next start waits for Enter. The second form only reads finished sessions (folders of logs\\runs).

What is compared is the scene "world" of tools/analyze_frames.py (method tz-1): every frame from five seconds after the
first in-world frame to the last one, also the map and the pause menu; "FPS без карты и паузы" counts the frames of
that scene with at least 3000 draws alone. The sessions must have run with the same picture settings: the switches each
run.txt recorded are compared, and a difference in resolution, render scale, upscaler, preset, sharpness, anisotropy or
frame generation is refused unless --allow-different says otherwise; any other difference is listed. A difference
smaller than the spread between repeats of one side is called what it is: not shown. Standard library only.
"""
from __future__ import annotations

import argparse
import importlib.util
import re
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
PICTURE = ("RESOLUTION", "UPSCALER", "UPSCALER_SCALE", "DLSS_PRESET", "SHARPENING", "ANISOTROPY", "FRAME_GENERATION",
           "TEXTURE_DETAIL", "FRAME_RATE")
PREFIXES = ("COGNAC_", "VICTORIA_", "LARP_", "VODKA_")
OPTIONS = "options.ini"          # the profile's options file as the session used it, kept by launch.ps1 since 1.5.0.0
# Rows of it that change the work or its pacing and not the picture.
NOT_PICTURE = ("pipeline_prewarm", "texture_pace", "texture_upgrades_a_frame", "game_clock", "frame_rate", "layer_mips_off_thread")
# (key of scene_metrics, title, digits, True when more is better)
FIGURES = (("fps", "FPS", 2, True), ("dense", "FPS без карты и паузы (кадры от 3000 отрисовок)", 2, True), ("low1", "1 % low, FPS", 2, True), ("low01", "0,1 % low, FPS", 2, True),
           ("p50", "p50, мс", 2, False), ("p95", "p95, мс", 2, False), ("p99", "p99, мс", 2, False),
           ("hitch100", "кадров > 100 мс в минуту", 2, False), ("hitch250", "кадров > 250 мс в минуту", 2, False),
           ("below20", "время ниже 20 FPS, %", 1, False))
LEVELS = (("Первый рубеж: 20 FPS", 20.0, 50.0, 17.0), ("Основная цель: 25 FPS", 25.0, 40.0, 20.0),
          ("Дальнейшая цель: 30 FPS", 30.0, 1000 / 30, 25.0))


class Refused(Exception):
    """The comparison would mean nothing (the text is for the user)."""


def analyzer():
    name = "cognac_analyze_frames"
    module = sys.modules.get(name)
    if module is None:
        spec = importlib.util.spec_from_file_location(name, HERE / "analyze_frames.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules[name] = module
        spec.loader.exec_module(module)
    return module


def switches(run: Path) -> dict:
    """{NAME without its prefix: value} of the `set` line of run.txt; a later one of the same name wins, as at the start."""
    found = {}
    try:
        text = (run / "run.txt").read_text(encoding="utf-8-sig", errors="replace")
    except OSError:
        return found
    for line in text.splitlines():
        if line.startswith("set "):
            for item in line[4:].split():
                name, separator, value = item.partition("=")
                for prefix in PREFIXES:
                    if separator and name.startswith(prefix):
                        found[name[len(prefix):]] = value
    return found


def options(run: Path) -> dict | None:
    """{row: value} of the options file the session ran with (a later line of the same row wins, as in the runtime);
    None when the session kept none."""
    try:
        text = (run / OPTIONS).read_text(encoding="utf-8-sig", errors="replace")
    except OSError:
        return None
    found = {}
    for line in text.splitlines():
        line = line.strip()
        key, separator, value = line.partition("=")
        if separator and line[0] not in "#;[":
            found[key.strip().lower()] = value.strip()
    return found


def identity(run: Path) -> dict:
    found = {}
    try:
        text = (run / "run.txt").read_text(encoding="utf-8-sig", errors="replace")
    except OSError:
        return found
    for line in text.splitlines():
        key, _space, value = line.partition(" ")
        if key in ("exe", "started", "ended", "exit", "label"):
            found[key] = value.strip()
    return found


def measure(run: Path, min_draws: int = 3000) -> dict:
    """The figures of one session's "world"; Refused when it has none."""
    af = analyzer()
    loaded = af.load_rows(run / "frames.csv")
    world = af.auto_scenes(loaded.rows, min_draws).get("world") or []
    if not world:
        raise Refused(f"{run.name}: no frames in the world (frames.csv: "
                      f"{', '.join(f'{k} {v}' for k, v in loaded.excluded.items()) or len(loaded.rows)})")
    metrics = af.scene_metrics(world)
    window = metrics["windows"].get(1.0)
    dense = [row.interval_us for row in world if row.draws >= min_draws]
    return {"run": run, "identity": identity(run), "switches": switches(run), "options": options(run),
            "seconds": metrics["seconds"],
            "frames": metrics["frames"], "fps": metrics["fps"],
            "dense": 1e6 * len(dense) / sum(dense), "low1": metrics["low1"], "low01": metrics["low01"],
            "p50": metrics["p50"], "p95": metrics["p95"], "p99": metrics["p99"],
            "hitch100": metrics["over_per_minute"][100.0], "hitch250": metrics["over_per_minute"][250.0],
            "below20": 100.0 * window["below20"] if window else float("nan"), "max": metrics["max"]}


def differences(sessions: list[dict]) -> tuple[list[str], list[str]]:
    """(differences in the picture, other differences) between the switches of the sessions, as lines."""
    names = sorted({name for s in sessions for name in s["switches"]})
    picture, other = [], []
    for name in names:
        values = [s["switches"].get(name) for s in sessions]
        if len(set(values)) > 1:
            line = f"{name}: " + ", ".join(f"{s['run'].name} = {v if v is not None else 'не задано'}"
                                           for s, v in zip(sessions, values))
            (picture if name in PICTURE else other).append(line)
    kept = [s for s in sessions if s.get("options") is not None]
    for name in sorted({name for s in kept for name in s["options"]}):
        values = [s["options"].get(name) for s in kept]
        if len(set(values)) > 1:
            line = f"{OPTIONS}, {name}: " + ", ".join(f"{s['run'].name} = {v if v is not None else 'не задано'}"
                                                      for s, v in zip(kept, values))
            (other if name in NOT_PICTURE else picture).append(line)
    if kept and len(kept) < len(sessions):
        other.append(f"{OPTIONS} записан не во всех заездах: его строки сравнить нельзя "
                     f"({', '.join(s['run'].name for s in sessions if s.get('options') is None)})")
    return picture, other


def verdict(a: list[float], b: list[float], more_is_better: bool) -> tuple[float, str]:
    """(median B − median A, words). With repeats on both sides a difference counts only when the ranges of the two
    sides do not overlap; with a single session a side nothing can be said about the spread."""
    delta = statistics.median(b) - statistics.median(a)
    if len(a) < 2 or len(b) < 2:
        return delta, "разброс неизвестен (нужно по 2–3 заезда)"
    if min(b) <= max(a) and min(a) <= max(b):
        return delta, "в пределах разброса"
    better = (delta > 0) == more_is_better
    return delta, "лучше" if better else "хуже"


def number(value: float, digits: int) -> str:
    return "—" if value != value else f"{value:.{digits}f}".replace(".", ",")


def spread(values: list[float], digits: int) -> str:
    values = [v for v in values if v == v]
    if not values:
        return "—"
    middle = number(statistics.median(values), digits)
    return middle if len(values) == 1 else f"{middle} ({number(min(values), digits)}–{number(max(values), digits)})"


def report(a: list[dict], b: list[dict], allow_different: bool = False) -> str:
    picture, other = differences(a + b)
    if picture and not allow_different:
        raise Refused("the sessions ran with different picture settings:\n  " + "\n  ".join(picture))
    lines = ["# Сравнение A и B", "",
             "Метод tz-1 (tools/analyze_frames.py), сцена «world»: все кадры мира после первых пяти секунд. "
             "В ячейке медиана по заездам и в скобках разброс.", "",
             "| Показатель | A | B | Разница B − A | Вывод |", "|---|---:|---:|---:|---|"]
    for key, title, digits, more in FIGURES:
        left, right = [s[key] for s in a], [s[key] for s in b]
        delta, words = verdict(left, right, more)
        sign = "+" if delta > 0 else ""
        lines.append(f"| {title} | {spread(left, digits)} | {spread(right, digits)} | {sign}{number(delta, digits)} | {words} |")
    lines += ["", "## Пороги (каждый заезд отдельно)", "", "| Порог | A | B |", "|---|---|---|"]
    for title, fps, p95, low in LEVELS:
        def passed(sessions):
            good = sum(1 for s in sessions if s["fps"] >= fps and s["p95"] <= p95 and s["low1"] >= low)
            return f"{good} из {len(sessions)}"
        lines.append(f"| {title} (p95 ≤ {number(p95, 2)} мс, 1 % low ≥ {number(low, 0)}) | {passed(a)} | {passed(b)} |")
    lines += ["", "## Заезды", "", "| Сторона | Сеанс | EXE (SHA-256) | Секунд | Кадров | FPS | Самый длинный кадр, мс | Код выхода |",
              "|---|---|---|---:|---:|---:|---:|---|"]
    for side, sessions in (("A", a), ("B", b)):
        for s in sessions:
            who = s["identity"]
            lines.append(f"| {side} | {s['run'].name} | {who.get('exe', '—')[:16]} | {number(s['seconds'], 0)} | {s['frames']} |"
                         f" {number(s['fps'], 2)} | {number(s['max'], 0)} | {who.get('exit', '—')} |")
    short = [s["run"].name for s in a + b if s["seconds"] < 150]
    if short:
        lines += ["", f"Короче 2,5 минут: {', '.join(short)}. Низкие проценты по таким заездам ненадёжны."]
    if len(a) < 3 or len(b) < 3:
        lines += ["", "Для подтверждения нужно не меньше трёх сопоставимых заездов на сторону."]
    if picture:
        lines += ["", "**Настройки картинки различались:**", ""] + [f"- {line}" for line in picture]
    if other:
        lines += ["", "Другие различия в переключателях:", ""] + [f"- {line}" for line in other]
    return "\n".join(lines) + "\n"


def newest_run(root: Path, label: str, since: float) -> Path:
    runs = [p for p in (root / "logs" / "runs").glob(f"*_{label}") if p.is_dir() and p.stat().st_mtime >= since - 2]
    if not runs:
        raise Refused(f"{root}: no session labelled {label} was saved")
    return max(runs, key=lambda p: p.stat().st_mtime)


def drive(roots: dict, order: str, label: str, ask=input, say=print) -> dict:
    """Starts the runtimes in turn and returns {"A": [run folders], "B": [...]}."""
    done: dict = {"A": [], "B": []}
    for index, side in enumerate(order, 1):
        root, name = roots[side], f"{label}-{index}{side}"
        say(f"\nЗаезд {index} из {len(order)}: сторона {side}, {root}\n"
            "Тот же маршрут, та же погода и время суток, 3–5 минут, потом выход из игры.")
        ask("Enter — запустить, Ctrl+C — закончить. ")
        since = time.time()
        subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                        str(root / "bin" / "launch.ps1"), "-CognacMode", "clear", "-Label", name], cwd=root, check=False)
        run = newest_run(root, name, since)
        try:
            figures = measure(run)
            say(f"  {run.name}: {number(figures['fps'], 2)} FPS, p99 {number(figures['p99'], 1)} мс, "
                f"{number(figures['seconds'], 0)} с в мире")
            done[side].append(run)
        except Refused as err:
            say(f"  заезд не засчитан: {err}")
    return done


def main(argv=None) -> int:
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--a", type=Path)
    parser.add_argument("--b", type=Path)
    parser.add_argument("--runs-a", type=Path, nargs="+", default=[])
    parser.add_argument("--runs-b", type=Path, nargs="+", default=[])
    parser.add_argument("--order", default="ABBA")
    parser.add_argument("--label", default="ab")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--allow-different", action="store_true")
    args = parser.parse_args(argv)
    try:
        if args.a or args.b:
            if not args.a or not args.b:
                raise Refused("give both --a and --b")
            if not re.fullmatch(r"[AB]{2,12}", args.order) or len(set(args.order)) < 2:
                raise Refused("--order: letters A and B, for example ABBA")
            if not re.fullmatch(r"[A-Za-z0-9_.-]{1,30}", args.label):
                raise Refused("--label: letters, digits, _ . - only (at most 30)")
            roots = {"A": args.a.resolve(), "B": args.b.resolve()}
            for side, root in roots.items():
                if not (root / "bin" / "launch.ps1").is_file() or not (root / "bin" / "Cognac.exe").is_file():
                    raise Refused(f"{side}: {root} is not a Cognac runtime (bin\\launch.ps1, bin\\Cognac.exe)")
            runs = drive(roots, args.order, args.label)
        else:
            runs = {"A": args.runs_a, "B": args.runs_b}
        if not runs["A"] or not runs["B"]:
            raise Refused("each side needs at least one finished session")
        text = report([measure(Path(r)) for r in runs["A"]], [measure(Path(r)) for r in runs["B"]], args.allow_different)
    except KeyboardInterrupt:
        print("\nпрервано", file=sys.stderr)
        return 130
    except Refused as err:
        print(f"refused: {err}", file=sys.stderr)
        return 2
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(text, encoding="utf-8")
        print(f"\n{args.out}\n")
    print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
