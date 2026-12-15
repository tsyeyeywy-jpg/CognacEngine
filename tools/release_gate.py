#!/usr/bin/env python3
"""The checks before a release: a candidate runtime against the last verified one, on fixed scenarios.

    python -I tools/release_gate.py plan
    python -I tools/release_gate.py run    --baseline ROOT --candidate ROOT [--scenarios turn,drive] [--repeats 3]
    python -I tools/release_gate.py images --baseline ROOT --candidate ROOT --into DIR
    python -I tools/release_gate.py check  --baseline ROOT --candidate ROOT [--images DIR] [--test-log FILE ...]
                                           [--out FILE]
    python -I tools/release_gate.py picture FILE.png [FILE.png ...]

`plan` prints the scenarios. `run` starts the game, in turn the one and the other runtime (ABBA...), each session under
the label gate-<scenario>-<n>; the camera of the scenario "turn" is moved by the tool itself (COGNAC_INPUT_LIVE, the
same steps at the same moments in every session), the others are played by hand on the route the plan describes.
`images` plays the turn once more on each side and keeps a picture of every 60th frame: these sessions are slower and
are never measured. `check` starts nothing: it reads the saved sessions and says one of three things:

    можно выпускать    every scenario has its repeats, nothing got worse beyond the spread, nothing broke
    нельзя выпускать   a crash, a lost card, a freeze that repeats, a figure worse beyond the spread of the repeats,
                       a failed test, a picture the owner called a defect
    данных не хватает  a scenario without its repeats, no pictures looked at, no test logs: not a pass

Exit codes: 0, 1 and 3 in that order; 2 for a comparison that would mean nothing (other picture settings, another
card, driver or game build on the two sides). Either side may be Cognac Next (runtime-next): what its log and its kept
files say in other words is read too, and what the two runtimes do differently by themselves is noted.

A figure counts as worse only when the ranges of the two sides do not touch AND the medians differ by more than the
floor below: with three repeats a side two ranges part by chance once in twenty, and there are many figures.

`picture` looks at pictures alone: the 16x16 grid of the tiled lighting (square shadows) is found by its known place in
the picture, whole black and whole white blocks are counted, and fine detail is put in one figure. These are hints where
to look, never a verdict. Standard library only.
"""
from __future__ import annotations

import argparse
import datetime
import html
import importlib.util
import json
import os
import re
import statistics
import struct
import subprocess
import sys
import time
import zlib
from pathlib import Path
from typing import NamedTuple

HERE = Path(__file__).resolve().parent
ANSI = re.compile(r"\x1b\[[0-9;]*m")
PASS, BLOCK, REFUSED, INCOMPLETE = 0, 1, 2, 3
WORDS = {PASS: "можно выпускать", BLOCK: "нельзя выпускать", INCOMPLETE: "данных не хватает"}
REPEATS = 3


class Refused(Exception):
    """The comparison would mean nothing (the text is for the user)."""


def sibling(name: str):
    key = f"cognac_{name}"
    module = sys.modules.get(key)
    if module is None:
        spec = importlib.util.spec_from_file_location(key, HERE / f"{name}.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules[key] = module
        spec.loader.exec_module(module)
    return module


# ------------------------------------------------------------------------------------------------- the scenarios

class Phase(NamedTuple):
    name: str
    start: float
    end: float


def turn_steps() -> tuple[list[tuple[float, str]], list[Phase]]:
    """The camera's way in the scenario "turn": (seconds, step) and the phases. Two passes: in the first each view is
    new, in the second it was shown before."""
    steps: list[tuple[float, str]] = []
    phases: list[Phase] = []
    now = 0.0

    def phase(name: str, length: float, moves: list[tuple[float, str]]) -> None:
        nonlocal now
        phases.append(Phase(name, now, now + length))
        steps.extend((now + at, what) for at, what in moves)
        now += length

    for number in (1, 2):
        mark = "первый" if number == 1 else "повторный"
        phase(f"стоим, {mark} проход", 8.0, [])
        phase(f"медленно вправо, {mark} проход", 15.0, [(0.0, "stick r 0.35 0"), (13.0, "stick r 0 0")])
        phase(f"быстро влево, {mark} проход", 4.0, [(0.0, "stick r -1 0"), (2.5, "stick r 0 0")])
        moves = []
        for turn in range(8):
            moves += [(1.5 * turn, "stick r 1 0"), (1.5 * turn + 0.8, "stick r 0 0")]
        phase(f"резкие развороты, {mark} проход", 13.0, moves)
        moves = []
        for turn in range(12):
            moves += [(0.7 * turn, "stick r 1 0"), (0.7 * turn + 0.35, "stick r -1 0")]
        phase(f"влево-вправо, {mark} проход", 10.0, moves + [(8.4, "stick r 0 0")])
    return steps, phases


class Scenario(NamedTuple):
    key: str
    title: str
    seconds: float      # of the world a session must hold to count
    route: str
    scripted: bool = False


SCENARIOS = (
    Scenario("turn", "Повороты камеры", 60.0,
             "Загрузите сохранение на оживлённой улице, выйдите из машины и встаньте на точке старта. Дальше камеру "
             "две минуты ведёт программа: стоим, медленный круг, быстрый круг обратно, восемь резких разворотов, "
             "двенадцать движений влево-вправо, и всё это второй раз. Мышь и клавиатуру не трогайте.", True),
    Scenario("drive", "Быстрая поездка", 150.0,
             "То же сохранение, машина на точке старта. 3–5 минут по одному кругу на полной скорости: два плотных "
             "квартала, мост, возврат к старту. Круг один и тот же во всех заездах."),
    Scenario("cars", "Появление машин и разворот", 90.0,
             "От точки старта 300 метров по прямой, резкий разворот на 180° ручником, обратно до старта. Пять раз."),
    Scenario("indoor", "Вход в здание и выход на улицу", 90.0,
             "Войдите в одно и то же здание, постойте 15 секунд, выйдите на улицу, постойте 15 секунд. Три раза."),
)
BY_KEY = {s.key: s for s in SCENARIOS}
CONDITIONS = ("Одинаковые для обеих сторон: сохранение, погода и время суток (ясно, 12:00, через F10), профиль, "
              "генерация кадров выключена, фоновые программы закрыты. Перед первым заездом каждой стороны один раз "
              "дойдите до управления и выйдите: так кэши обеих сборок прогреты.")


# ------------------------------------------------------------------------------------------------- the sessions

def conditions(run: Path) -> dict:
    """What the session ran on and what went wrong in it, from play.log and run.txt."""
    found = {"errors": [], "lost_card": False}
    for line in _text(run / "run.txt").splitlines():
        key, _space, value = line.partition(" ")
        if key in ("exe", "exit"):
            found[key] = value.strip()
    text = ANSI.sub("", _text(run / "play.log"))
    for key, pattern in (("gpu", r"(?m)^gpu\s+(.+?) \(vendor"), ("driver", r"(?m)^gpu\s.*?driver ([\d.]+)"),
                         ("game", r"(?m)^build\s+(.+)$"), ("console", r"(?m)^console\s+(.+)$"),
                         ("heap", r"(?m)^nvidia\s+shader heap: (.+)$"),
                         ("render", r"first upscaler dispatch render=(\d+x\d+)"),
                         ("output", r"first upscaler dispatch render=\d+x\d+ upscale=(\d+x\d+)")):
        match = re.search(pattern, text)
        if match:
            found[key] = match.group(1).strip()
    # The two runtimes have names of their own for one game build: it is known by the hash beside the name.
    digest = re.search(r"\(([0-9a-f]{64})\)$", found.get("game", ""))
    if digest:
        found["game"] = digest.group(1)
    made = re.search(r"every queued one is made.*?created_without_blob=(\d+).*?shader_cache_hits=(\d+)", text)
    cold = (int(made.group(1)) > 1000 or int(made.group(2)) == 0) if made else None
    # Cognac Next says it at one or two points of the start, the last of them with the most in it.
    for line in re.finditer(r"pipelines: .*? cache reuse .*?shader_hits=(\d+) shader_misses=(\d+) .*?made_without=(\d+)", text):
        hits, misses, without = (int(n) for n in line.groups())
        cold = without > 1000 or misses > hits
    if cold is not None:
        unused = re.search(r"pipeline warm manifest: (.*?; not used|no entries)", text)
        found["cache"] = ("холодный" if cold else
                          "прогрет, список прогрева составлен заново" if unused else "прогрет")
    if re.search(r"0x887a000[0-9a-f]", text, re.I) and re.search(r"device (was )?removed|Present did not plainly succeed", text, re.I):
        found["lost_card"] = True
    errors: dict[str, int] = {}
    for match in re.finditer(r"(?m)^\S+Z\s+ERROR\s+(\S+): (.{0,90})", text):
        line = f"{match.group(1)}: {re.sub(r'[0-9]+', '#', match.group(2))}"
        errors[line] = errors.get(line, 0) + 1
    found["errors"] = sorted(errors.items(), key=lambda item: -item[1])[:5]
    if "panicked at" in text:
        found["errors"].insert(0, ("внутренняя ошибка программы (panicked)", text.count("panicked at")))
    return found


def _text(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8-sig", errors="replace")
    except OSError:
        return ""


def sessions(root: Path, scenario: str, label: str = "gate") -> list[Path]:
    """The saved sessions of a scenario, oldest first."""
    found = [p for p in (root / "logs" / "runs").glob(f"*_{label}-{scenario}-*") if (p / "frames.csv").is_file()]
    return sorted((p for p in found if re.search(rf"_{re.escape(label)}-{re.escape(scenario)}-\d+$", p.name)),
                  key=lambda p: p.name)


def clock_offset(run: Path, rows: list) -> float | None:
    """The moment (seconds since 1970) frames.csv counts its t_us from: many lines of play.log carry both the time and
    the number of a frame. On four archived sessions 60 to 160 such lines agree within a millisecond."""
    by_frame = {row.frame: row.t_us for row in rows}
    found = []
    for match in re.finditer(r"(?m)^(\S+Z)\s+\w+ larp_gpu::\S+: .*?\bframe[ =](\d+)\b", ANSI.sub("", _text(run / "play.log"))):
        at = by_frame.get(int(match.group(2)))
        if at is not None:
            try:
                moment = datetime.datetime.fromisoformat(match.group(1).replace("Z", "+00:00"))
            except ValueError:
                continue
            found.append(moment.timestamp() - at / 1e6)
    return statistics.median(found) if len(found) >= 3 else None


def phase_frames(run: Path, rows: list, phases: list[Phase]) -> dict[str, list]:
    """{phase name: its frames}, from the moment the camera's way began (steps.json, written by `run`)."""
    try:
        began = float(json.loads(_text(run / "steps.json"))["began"])
    except (ValueError, KeyError, TypeError):
        return {}
    offset = clock_offset(run, rows)
    if offset is None:
        return {}
    origin = 1e6 * (began - offset)
    return {p.name: [row for row in rows if origin + 1e6 * p.start <= row.t_us < origin + 1e6 * p.end] for p in phases}


def measure(run: Path, scenario: Scenario) -> dict:
    """compare_ab's figures of a session, its conditions, and for the turn the figures of each phase."""
    ab, af = sibling("compare_ab"), sibling("analyze_frames")
    result = ab.measure(run)
    rows = af.load_rows(run / "frames.csv").rows
    world = af.auto_scenes(rows, 3000).get("world") or []
    metrics = af.scene_metrics(world)
    result["hitch66"] = metrics["over_per_minute"][66.7]
    result["conditions"] = conditions(run)
    result["phases"] = {}
    if scenario.scripted:
        for name, frames in phase_frames(run, rows, turn_steps()[1]).items():
            if len(frames) >= 20:
                found = af.scene_metrics(frames)
                result["phases"][name] = {"fps": found["fps"], "p95": found["p95"], "p99": found["p99"], "max": found["max"],
                                          "over40": 100.0 * sum(r.interval_us > 40000 for r in frames) / len(frames),
                                          "over66": sum(r.interval_us > 66700 for r in frames),
                                          "over100": sum(r.interval_us > 100000 for r in frames)}
    return result


# ------------------------------------------------------------------------------------------------- the verdict

# (key, title, digits, more is better, smallest difference that counts: a share of the baseline, or an absolute one)
FIGURES = (("dense", "FPS в мире", 2, True, 0.02, 0.0), ("low1", "1 % low, FPS", 2, True, 0.04, 0.0),
           ("p95", "p95, мс", 1, False, 0.03, 0.0), ("p99", "p99, мс", 1, False, 0.04, 0.0),
           ("hitch66", "кадров > 66,7 мс в минуту", 1, False, 0.10, 3.0),
           ("hitch100", "кадров > 100 мс в минуту", 1, False, 0.10, 1.0),
           ("hitch250", "кадров > 250 мс в минуту", 2, False, 0.0, 0.3))


def worse(a: list[float], b: list[float], more: bool, share: float, floor: float) -> bool | None:
    """Whether B is worse beyond the spread and the floor; None when the repeats do not allow an answer."""
    a, b = [v for v in a if v == v], [v for v in b if v == v]
    if len(a) < 2 or len(b) < 2:
        return None
    delta = statistics.median(b) - statistics.median(a)
    if (delta < 0) != more or delta == 0:
        return False
    apart = min(a) > max(b) if more else min(b) > max(a)
    return apart and abs(delta) > max(share * abs(statistics.median(a)), floor)


class Result(NamedTuple):
    verdict: int
    blocks: list
    missing: list
    notes: list
    table: list
    measured: dict


def judge(sides: dict, repeats: int = REPEATS, scenarios=SCENARIOS) -> Result:
    """`sides`: {"A": {scenario key: [measured sessions]}, "B": ...}."""
    blocks, missing, notes, table = [], [], [], []
    every = [s for side in sides.values() for runs in side.values() for s in runs]
    ab = sibling("compare_ab")
    if every:
        picture, _other = ab.differences(every)
        if picture:
            raise Refused("настройки картинки в заездах различались:\n  " + "\n  ".join(picture))
        notes += ab.between_runtimes(every)
        for key, title in (("gpu", "видеокарта"), ("driver", "драйвер"), ("game", "сборка игры"), ("console", "консольный режим"),
                           ("render", "внутреннее разрешение"), ("output", "выходное разрешение")):
            values = {s["conditions"].get(key) for s in every} - {None}
            if len(values) > 1:
                raise Refused(f"в заездах различалось: {title} ({', '.join(sorted(values))})")
    for side, word in (("A", "проверенная версия"), ("B", "кандидат")):
        programs = {s["conditions"].get("exe") for runs in sides[side].values() for s in runs} - {None}
        if len(programs) > 1:
            raise Refused(f"{word}: заезды сделаны разными Cognac.exe ({', '.join(sorted(p[:12] for p in programs))})")
    heaps = {side: {s["conditions"].get("heap") for runs in sides[side].values() for s in runs} - {None} for side in "AB"}
    if heaps["A"] and heaps["B"] and heaps["A"] != heaps["B"]:
        notes.append(f"профиль NVIDIA (куча шейдеров) у сторон разный: A — {', '.join(sorted(heaps['A']))}; "
                     f"B — {', '.join(sorted(heaps['B']))}")
    # What the verified version writes too is no news: only a line it never wrote blocks the candidate.
    known = {line for runs in sides["A"].values() for s in runs for line, _count in s["conditions"]["errors"]}
    for scenario in scenarios:
        good = {}
        for side, word in (("A", "проверенная версия"), ("B", "кандидат")):
            good[side] = []
            for s in sides[side].get(scenario.key, []):
                where, what = f"{scenario.title}, {word}, {s['run'].name}", s["conditions"]
                broken = None
                if what["lost_card"]:
                    broken = "потеряна видеокарта (0x887A…)"
                elif what.get("exit") not in (None, "0"):
                    broken = f"игра завершилась с кодом {what['exit']}"
                if broken:
                    (blocks if side == "B" else notes).append(f"{where}: {broken}")
                    continue
                if side == "B":
                    for line, count in what["errors"]:
                        (notes if line in known else blocks).append(
                            f"{where}: ошибка в журнале{', такая же есть у проверенной версии' if line in known else ''}: "
                            f"{line} ({count} раз)")
                if s["seconds"] < scenario.seconds:
                    notes.append(f"{where}: заезд короткий ({s['seconds']:.0f} с в мире), не засчитан")
                    continue
                good[side].append(s)
            if len(good[side]) < repeats:
                missing.append(f"{scenario.title}: {word} — {len(good[side])} из {repeats} заездов")
        a, b = good["A"], good["B"]
        if not a or not b:
            continue
        caches = {s["conditions"].get("cache") for s in a + b} - {None}
        if len(caches) > 1:
            notes.append(f"{scenario.title}: состояние кэша в заездах разное ({', '.join(sorted(caches))})")
        for key, title, digits, more, share, floor in FIGURES:
            left, right = [s[key] for s in a], [s[key] for s in b]
            bad = worse(left, right, more, share, floor)
            good_change = worse(right, left, more, share, floor)
            word = "мало заездов" if bad is None else "хуже" if bad else "лучше" if good_change else "без разницы"
            table.append((scenario.title, title, ab.spread(left, digits), ab.spread(right, digits), word))
            if bad:
                blocks.append(f"{scenario.title}: {title} хуже: {ab.spread(left, digits)} → {ab.spread(right, digits)}")
        # A freeze that repeats: in at least two sessions of the candidate, and in none of the verified version's.
        frozen = [s for s in b if s["hitch250"] > 0]
        if len(frozen) >= 2 and not any(s["hitch250"] > 0 for s in a):
            blocks.append(f"{scenario.title}: паузы дольше 250 мс в {len(frozen)} из {len(b)} заездов кандидата, "
                          "у проверенной версии их нет")
        if scenario.scripted:
            for phase in turn_steps()[1]:
                left = [s["phases"][phase.name] for s in a if phase.name in s["phases"]]
                right = [s["phases"][phase.name] for s in b if phase.name in s["phases"]]
                if not left or not right:
                    continue
                bad = worse([p["p99"] for p in left], [p["p99"] for p in right], False, 0.06, 4.0)
                word = "мало заездов" if bad is None else "хуже" if bad else "не хуже"
                table.append((f"{scenario.title}: {phase.name}", "p99, мс", ab.spread([p["p99"] for p in left], 1),
                              ab.spread([p["p99"] for p in right], 1), word))
                if bad:
                    blocks.append(f"{scenario.title}, {phase.name}: p99 хуже: {ab.spread([p['p99'] for p in left], 1)} → "
                                  f"{ab.spread([p['p99'] for p in right], 1)} мс")
            if any(s["phases"] == {} for s in a + b):
                notes.append(f"{scenario.title}: не для всех заездов записано начало движения камеры, фазы не разделены")
    verdict = BLOCK if blocks else INCOMPLETE if missing else PASS
    return Result(verdict, blocks, missing, notes, table, sides)


def test_logs(files: list[Path]) -> tuple[list[str], list[str], list[str]]:
    """(blocks, missing, notes) from the saved output of `cargo test` and `python -m unittest`."""
    blocks, notes = [], []
    if not files:
        return [], ["журналы автономных тестов не переданы (--test-log)"], []
    for path in files:
        text = ANSI.sub("", _text(path))
        passed = sum(int(n) for n in re.findall(r"test result: ok\. (\d+) passed", text))
        python = re.search(r"(?m)^Ran (\d+) tests? in", text)
        failed = bool(re.search(r"test result: FAILED|(?m:^FAILED \()|(?m:^error(\[E\d+\])?: )|panicked at .*\n.*test .* failed", text))
        if failed:
            blocks.append(f"тесты не прошли: {path.name}")
        elif python and re.search(r"(?m)^OK", text):
            notes.append(f"{path.name}: {python.group(1)} тестов, все прошли")
        elif passed:
            notes.append(f"{path.name}: {passed} тестов, все прошли")
        else:
            blocks.append(f"{path.name}: в журнале нет итога тестов")
    return blocks, [], notes


# ------------------------------------------------------------------------------------------------- the pictures

class Picture(NamedTuple):
    width: int
    height: int
    green: list     # a bytes object a row: the green channel stands for brightness


def read_png(path: Path) -> Picture:
    """An 8-bit RGB or RGBA PNG without interlace (what the runtime's captures and the usual tools write)."""
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise Refused(f"{path.name}: не PNG")
    at, body, header = 8, [], None
    while at + 8 <= len(data):
        length, kind = struct.unpack(">I4s", data[at:at + 8])
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", data[at + 8:at + 21])
        elif kind == b"IDAT":
            body.append(data[at + 8:at + 8 + length])
        at += 12 + length
    if header is None or header[2] != 8 or header[3] not in (2, 6) or header[6]:
        raise Refused(f"{path.name}: нужен PNG 8 бит RGB или RGBA без чересстрочной развёртки")
    width, height, step = header[0], header[1], 3 if header[3] == 2 else 4
    raw, stride = zlib.decompress(b"".join(body)), width * step
    rows, before = [], bytes(stride)
    for y in range(height):
        start = y * (stride + 1)
        kind, line = raw[start], raw[start + 1:start + 1 + stride]
        if kind:
            line = _unfilter(kind, bytearray(line), before, step)
        rows.append(bytes(line[1::step]))
        before = line
    return Picture(width, height, rows)


def _unfilter(kind: int, line: bytearray, before: bytes, step: int) -> bytes:
    if kind == 2:
        return bytes((a + b) & 255 for a, b in zip(line, before))
    for i in range(len(line)):
        left = line[i - step] if i >= step else 0
        if kind == 1:
            add = left
        elif kind == 3:
            add = (left + before[i]) >> 1
        else:
            corner = before[i - step] if i >= step else 0
            guess = left + before[i] - corner
            a, b, c = abs(guess - left), abs(guess - before[i]), abs(guess - corner)
            add = left if a <= b and a <= c else before[i] if b <= c else corner
        line[i] = (line[i] + add) & 255
    return bytes(line)


def _grid_score(profile: list[float], first: int, period: float) -> float:
    """How much more the picture changes on the lines of the grid than between them. `profile[i]` is the mean change
    between line first+i and the next; the grid's lines lie at multiples of `period` from the picture's edge."""
    on, off = [], []
    for i, value in enumerate(profile):
        place = (first + i + 1) / period
        (on if abs(place - round(place)) * period <= 1.01 else off).append(value)     # 1.01: one pixel, whatever the rounding
    if len(on) < 4 or not off:
        return 0.0
    between = statistics.fmean(off)
    return 0.0 if statistics.fmean(on) - between < 0.35 else statistics.fmean(on) / max(between, 0.15) - 1.0


def picture_figures(picture: Picture, render: tuple[int, int] | None = None, region: tuple[int, int] = (320, 240)) -> dict:
    """{"blocks": score, "blocks_at": (x, y), "detail": figure, "black": %, "white": %}. `render` is the size the game
    was drawn at: the tiled lighting works on 16x16 of its pixels."""
    width, height, green = picture
    period_x = 16.0 * width / render[0] if render else 16.0
    period_y = 16.0 * height / render[1] if render else 16.0
    best, place = 0.0, None
    for top in range(0, height - region[1] + 1, region[1]):
        for left in range(0, width - region[0] + 1, region[0]):
            right, bottom = min(left + region[0], width - 1), min(top + region[1], height - 1)
            columns = [0] * (right - left)
            lines = range(top, bottom, 3)
            for y in lines:
                row = green[y][left:right + 1]
                columns = [total + min(abs(a - b), 12) for total, a, b in zip(columns, row, row[1:])]
            score = _grid_score([c / len(lines) for c in columns], left, period_x)
            if score <= best:
                continue
            rows = []
            for y in range(top, bottom):
                a, b = green[y][left:right:3], green[y + 1][left:right:3]
                rows.append(sum(min(abs(p - q), 12) for p, q in zip(a, b)) / len(a))
            score = min(score, _grid_score(rows, top, period_y))
            if score > best:
                best, place = score, (left, top)
    near = far = 0
    for y in range(0, height, 8):
        row = green[y]
        near += sum(abs(a - b) for a, b in zip(row, row[1:]))
        far += sum(abs(a - b) for a, b in zip(row, row[4:]))
    black = white = blocks = 0
    for y in range(0, height - 15, 16):
        for x in range(0, width - 15, 16):
            blocks += 1
            cell = green[y][x:x + 16] + green[y + 7][x:x + 16] + green[y + 15][x:x + 16]
            black += max(cell) <= 1
            white += min(cell) >= 254
    return {"blocks": best, "blocks_at": place, "detail": near / far if far else 0.0,
            "black": 100.0 * black / max(blocks, 1), "white": 100.0 * white / max(blocks, 1)}


def captured(folder: Path, run: Path, phases: list[Phase]) -> dict[str, Path]:
    """{phase name: the picture taken nearest to its middle} of a session with captures."""
    af = sibling("analyze_frames")
    rows = af.load_rows(run / "frames.csv").rows
    found = phase_frames(run, rows, phases)
    pictures = {int(m.group(1)): p for p in folder.glob("frame-*.png") if (m := re.fullmatch(r"frame-(\d+)", p.stem))}
    result = {}
    for name, frames in found.items():
        if not frames:
            continue
        middle = frames[len(frames) // 2].frame
        near = min(pictures, key=lambda n: abs(n - middle), default=None)
        if near is not None and frames[0].frame <= near <= frames[-1].frame:
            result[name] = pictures[near]
    return result


def picture_page(pairs: list[tuple[str, Path, Path]], into: Path) -> Path:
    """A page with the two sides one above the other, to be looked at by eye."""
    lines = ["<!doctype html><meta charset='utf-8'><title>Cognac: снимки до и после</title>",
             "<style>body{background:#111;color:#eee;font:16px sans-serif;margin:24px}img{width:100%;display:block}"
             "figure{margin:0 0 32px}figcaption{padding:8px 0}</style>",
             "<h1>Снимки до и после</h1><p>Сверху проверенная версия, снизу кандидат. Когда посмотрите, создайте рядом файл "
             "<b>verdict.txt</b>: слово <b>ok</b>, если новых дефектов нет, или строка <b>дефект: что и где</b>.</p>"]
    for name, a, b in pairs:
        lines.append(f"<figure><figcaption>{html.escape(name)}: проверенная версия</figcaption>"
                     f"<img src='{html.escape(os.path.relpath(a, into).replace(os.sep, '/'))}'></figure>"
                     f"<figure><figcaption>{html.escape(name)}: кандидат</figcaption>"
                     f"<img src='{html.escape(os.path.relpath(b, into).replace(os.sep, '/'))}'></figure>")
    path = into / "index.html"
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


def picture_check(folder: Path | None) -> tuple[list[str], list[str], list[str]]:
    """(blocks, missing, notes) from the folder `images` made: the owner's word decides, the figures only point."""
    if folder is None:
        return [], ["контрольные снимки не сделаны (release_gate.py images)"], []
    try:
        taken = json.loads(_text(folder / "pictures.json"))
        pairs, render = taken["pairs"], tuple(taken["render"]) if taken.get("render") else None
    except (ValueError, KeyError, TypeError):
        return [], [f"{folder}: нет pictures.json от команды images"], []
    notes, missing, blocks = [], [], []
    for pair in pairs:
        a = picture_figures(read_png(folder / pair["a"]), render)
        b = picture_figures(read_png(folder / pair["b"]), render)
        if b["blocks"] > 0.8 and b["blocks"] > 2 * a["blocks"]:
            notes.append(f"снимок «{pair['name']}»: у кандидата видна сетка 16×16 около точки {b['blocks_at']}, посмотрите")
        if b["black"] > a["black"] + 1.0:
            notes.append(f"снимок «{pair['name']}»: чёрных блоков {a['black']:.1f} → {b['black']:.1f} %, посмотрите")
        if b["white"] > a["white"] + 1.0:
            notes.append(f"снимок «{pair['name']}»: белых блоков {a['white']:.1f} → {b['white']:.1f} %, посмотрите")
        notes.append(f"снимок «{pair['name']}»: мелкие детали {a['detail']:.3f} → {b['detail']:.3f}")
    word = _text(folder / "verdict.txt").strip()
    if not word:
        missing.append(f"снимки не просмотрены: откройте {folder / 'index.html'} и запишите verdict.txt")
    elif word.splitlines()[0].strip().lower() not in ("ok", "ок"):
        blocks.append(f"дефект на снимках: {word.splitlines()[0].strip()}")
    return blocks, missing, notes


# ------------------------------------------------------------------------------------------------- starting the game

def start(root: Path, label: str, sets: list[str]) -> subprocess.Popen:
    command = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(root / "bin" / "launch.ps1"),
               "-CognacMode", "clear", "-Label", label]
    if sets:
        command += ["-Set", ",".join(sets)]
    return subprocess.Popen(command, cwd=root)


def play_steps(live: Path, steps: list[tuple[float, str]], wait=time.sleep, clock=time.time) -> float:
    """Appends the steps to the live file, each at its moment (the runtime looks at the file every 50 ms). Returns the
    moment the way began."""
    began = clock()
    with open(live, "a", encoding="ascii", newline="\n") as stream:
        for at, what in sorted(steps, key=lambda step: step[0]):
            rest = at - (clock() - began)
            if rest > 0:
                wait(rest)
            stream.write(what + "\n")
            stream.flush()
    return began


def newest(root: Path, label: str) -> Path | None:
    return max((root / "logs" / "runs").glob(f"*_{label}"), key=lambda p: p.name, default=None)


def session(root: Path, scenario: Scenario, label: str, sets: list[str], ask=input, say=print, starter=start,
            player=play_steps, wait=time.sleep) -> int:
    """One session, from the start of the game to its end. Returns launch.ps1's exit code."""
    say(f"\n{scenario.title}: {root}\n{scenario.route}")
    live, began = None, None
    if scenario.scripted:
        live = root / "logs" / f"{label}.steps"
        live.parent.mkdir(parents=True, exist_ok=True)
        live.write_text("", encoding="ascii")
        if re.search(r"[,;]", str(live)):
            raise Refused(f"в пути {live} есть запятая или точка с запятой: launch.ps1 её не примет")
        sets = sets + [f"COGNAC_INPUT_LIVE={live}"]
    ask("Enter — запустить игру, Ctrl+C — закончить. ")
    process = starter(root, label, sets)
    if scenario.scripted:
        ask("Когда стоите на точке старта, нажмите здесь Enter и за 12 секунд вернитесь в окно игры. ")
        wait(12)
        steps, phases = turn_steps()
        began = player(live, steps)
        wait(phases[-1].end - steps[-1][0])
        say("Камера отпущена. Выйдите из игры обычным способом.")
    code = process.wait()
    run = newest(root, label)
    if began is not None and run is not None:
        (run / "steps.json").write_text(json.dumps({"began": began, "steps": steps}) + "\n", encoding="utf-8")
    if live:
        live.unlink(missing_ok=True)
    return code


def next_number(root: Path, scenario: str, label: str) -> int:
    numbers = [int(p.name.rsplit("-", 1)[1]) for p in (root / "logs" / "runs").glob(f"*_{label}-{scenario}-*")
               if p.name.rsplit("-", 1)[1].isdigit()]
    return max(numbers, default=0) + 1


def order(repeats: int) -> str:
    """ABBA, BAAB, ...: what drifts over the evening (heat, the game's clock) falls on both sides alike."""
    pairs = "".join("AB" if (i % 4) in (0, 3) else "BA" for i in range(repeats))
    return pairs


# ------------------------------------------------------------------------------------------------- the report

def report(result: Result, extra: tuple[list[str], list[str], list[str]], roots: dict) -> tuple[int, str]:
    blocks, missing, notes = result.blocks + extra[0], result.missing + extra[1], result.notes + extra[2]
    verdict = BLOCK if blocks else INCOMPLETE if missing else PASS
    lines = [f"# Проверка перед выпуском: {WORDS[verdict]}", "",
             f"Составлено {datetime.datetime.now():%d.%m.%Y %H:%M}. A — проверенная версия ({roots['A']}), "
             f"B — кандидат ({roots['B']}).", ""]
    for title, items in (("Что не даёт выпустить", blocks), ("Чего не хватает", missing), ("Замечания", notes)):
        if items:
            lines += [f"## {title}", ""] + [f"- {item}" for item in items] + [""]
    if result.table:
        lines += ["## Замеры", "", "В ячейке медиана по заездам и в скобках разброс.", "",
                  "| Сценарий | Показатель | A | B | Вывод |", "|---|---|---:|---:|---|"]
        lines += [f"| {' | '.join(row)} |" for row in result.table] + [""]
    used = [(side, key, s) for side in ("A", "B") for key, runs in result.measured[side].items() for s in runs]
    if used:
        lines += ["## Заезды", "", "| Сторона | Сценарий | Сеанс | Cognac.exe | Драйвер | Рендер → вывод | Кэш | Код выхода |",
                  "|---|---|---|---|---|---|---|---|"]
        for side, key, s in used:
            c = s["conditions"]
            lines.append(f"| {side} | {BY_KEY[key].title} | {s['run'].name} | {(c.get('exe') or '—')[:12]} | {c.get('driver', '—')} "
                         f"| {c.get('render', '—')} → {c.get('output', '—')} | {c.get('cache', '—')} | {c.get('exit', '—')} |")
    return verdict, "\n".join(lines) + "\n"


def plan_text() -> str:
    lines = [CONDITIONS, ""]
    for number, scenario in enumerate(SCENARIOS, 1):
        lines += [f"{number}. {scenario.title} ({scenario.key}). {scenario.route}", ""]
    return "\n".join(lines)


def collect(root: Path, given: list[str], label: str) -> dict:
    """{scenario: [measured sessions]}: those named on the command line (scenario=folder), else the saved gate-* ones."""
    chosen: dict[str, list[Path]] = {}
    for item in given:
        key, separator, path = item.partition("=")
        if not separator or key not in BY_KEY:
            raise Refused(f"нужно сценарий=папка, сценарии: {', '.join(BY_KEY)}; получено {item}")
        chosen.setdefault(key, []).append(Path(path))
    found = {}
    for scenario in SCENARIOS:
        runs = chosen.get(scenario.key) or ([] if given else sessions(root, scenario.key, label))
        found[scenario.key] = []
        for run in runs:
            try:
                found[scenario.key].append(measure(run, scenario))
            except sibling("compare_ab").Refused as err:
                # A session that never reached the world still says how it ended.
                what = conditions(run)
                found[scenario.key].append({"run": run, "seconds": 0.0, "switches": sibling("compare_ab").switches(run),
                                            "conditions": what, "phases": {}, "why": str(err)})
    return found


def main(argv=None) -> int:
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("plan")
    for name in ("run", "images", "check"):
        sub = commands.add_parser(name)
        sub.add_argument("--baseline", type=Path, required=True)
        sub.add_argument("--candidate", type=Path, required=True)
        sub.add_argument("--label", default="gate")
        if name == "run":
            sub.add_argument("--scenarios", default=",".join(BY_KEY))
        if name != "images":
            sub.add_argument("--repeats", type=int, default=REPEATS)
        if name == "images":
            sub.add_argument("--into", type=Path, required=True)
            sub.add_argument("--every", type=int, default=60)
        if name == "check":
            sub.add_argument("--images", type=Path)
            sub.add_argument("--test-log", type=Path, nargs="+", default=[])
            sub.add_argument("--baseline-run", action="append", default=[], metavar="SCENARIO=DIR")
            sub.add_argument("--candidate-run", action="append", default=[], metavar="SCENARIO=DIR")
            sub.add_argument("--out", type=Path)
    look = commands.add_parser("picture")
    look.add_argument("files", type=Path, nargs="+")
    look.add_argument("--render", help="the size the game was drawn at, as 1712x960")
    args = parser.parse_args(argv)
    try:
        if args.command == "plan":
            print(plan_text())
            return 0
        if args.command == "picture":
            render = tuple(int(n) for n in args.render.split("x")) if args.render else None
            for path in args.files:
                found = picture_figures(read_png(path), render)
                where = f", сильнее всего около {found['blocks_at']}" if found["blocks_at"] else ""
                print(f"{path.name}: сетка 16×16 {found['blocks']:.2f}{where}; детали {found['detail']:.3f}; "
                      f"чёрных блоков {found['black']:.1f} %, белых {found['white']:.1f} %")
            return 0
        roots = {"A": args.baseline.resolve(), "B": args.candidate.resolve()}
        if args.command == "check":
            sides = {"A": collect(roots["A"], args.baseline_run, args.label),
                     "B": collect(roots["B"], args.candidate_run, args.label)}
            result = judge(sides, args.repeats)
            logs, pictures = test_logs(args.test_log), picture_check(args.images)
            verdict, text = report(result, tuple(x + y for x, y in zip(logs, pictures)), roots)
            if args.out:
                args.out.parent.mkdir(parents=True, exist_ok=True)
                args.out.write_text(text, encoding="utf-8")
            print(text)
            return verdict
        for side, root in roots.items():
            if not (root / "bin" / "launch.ps1").is_file() or not (root / "bin" / "Cognac.exe").is_file():
                raise Refused(f"{root}: не рантайм Cognac (нет bin\\launch.ps1 или bin\\Cognac.exe)")
        print(CONDITIONS)
        if args.command == "images":
            return take_pictures(roots, args.into.resolve(), args.label, args.every)
        wanted = [key.strip() for key in args.scenarios.split(",") if key.strip()]
        if not wanted or any(key not in BY_KEY for key in wanted):
            raise Refused(f"--scenarios: {', '.join(BY_KEY)}")
        for key in wanted:
            for side in order(args.repeats):
                root = roots[side]
                session(root, BY_KEY[key], f"{args.label}-{key}-{next_number(root, key, args.label)}", [])
        print("\nЗаезды записаны. Итог: release_gate.py check с теми же --baseline и --candidate")
        return 0
    except KeyboardInterrupt:
        print("\nпрервано", file=sys.stderr)
        return 130
    except Refused as err:
        print(f"сравнение невозможно: {err}", file=sys.stderr)
        return REFUSED


def take_pictures(roots: dict, into: Path, label: str, every: int) -> int:
    folders, runs = {}, {}
    for side, root in roots.items():
        folders[side] = into / side
        folders[side].mkdir(parents=True, exist_ok=True)
        name = f"{label}-pictures-{next_number(root, 'pictures', label)}"
        session(root, BY_KEY["turn"], name, [f"COGNAC_CAPTURE={folders[side]}", "COGNAC_CAPTURE_WORLD=1",
                                            f"COGNAC_CAPTURE_WORLD_EVERY={every}", "COGNAC_CAPTURE_FULL=1"])
        runs[side] = newest(root, name)
        if runs[side] is None:
            raise Refused(f"{root}: сеанс {name} не сохранён")
    phases = turn_steps()[1]
    taken = {side: captured(folders[side], runs[side], phases) for side in roots}
    pairs = [(p.name, taken["A"][p.name], taken["B"][p.name]) for p in phases if p.name in taken["A"] and p.name in taken["B"]]
    if not pairs:
        raise Refused("ни одной пары снимков: нет начала движения камеры (steps.json) или снимки не записаны")
    size = conditions(runs["B"]).get("render")
    (into / "pictures.json").write_text(json.dumps({
        "render": [int(n) for n in size.split("x")] if size else None,
        "pairs": [{"name": n, "a": os.path.relpath(a, into), "b": os.path.relpath(b, into)} for n, a, b in pairs]},
        ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"Снимки готовы: откройте {picture_page(pairs, into)}, посмотрите пары и запишите рядом verdict.txt")
    return 0


if __name__ == "__main__":
    sys.exit(main())
