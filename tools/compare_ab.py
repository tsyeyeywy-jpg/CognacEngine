#!/usr/bin/env python3
"""Compares two Cognac runtimes on the same route: A the one in use, B the candidate.

    python -I tools/compare_ab.py --a D:\\CognacEngine-3060 --b D:\\CognacEngine-3060-Optimized\\runtime
        [--order ABBA] [--label ab] [--out report.md]
    python -I tools/compare_ab.py --runs-a RUN [RUN ...] --runs-b RUN [RUN ...] [--out report.md]

The first form starts the game: once for each letter of --order, through that runtime's own bin\\launch.ps1 with the
settings of its cognac-settings.json. Drive the same route each time (same save, same time of day, 3 to 5 minutes) and
leave the game; the next start waits for Enter. The second form only reads finished sessions (folders of logs\\runs).

What is compared is the scene "world" of tools/analyze_frames.py (method tz-1): every frame from five seconds after the
first in-world frame to the last one, also the map and the pause menu; "FPS mapless" counts the frames of
that scene with at least 3000 draws alone. The sessions must have run with the same picture settings: the switches each
run.txt recorded are compared, and a difference in resolution, render scale, upscaler, preset, sharpness, anisotropy or
frame generation is refused unless --allow-different says otherwise; any other difference is listed. A difference
smaller than the spread between repeats of one side is called what it is: not shown. Standard library only.

A side may be Cognac Next (runtime-next, a build of VODKA): its sessions keep settings.ini with VODKA's names of the
title's options, which are given the Cognac runtime's names here, and the switches its log says it does not read count
as not set. The two runtimes sharpen with filters of their own, NIS and RCAS, whose strengths are on different scales:
said beside the figures; the same number on both sides, or NIS 0.4 against RCAS 1 (measured about equal), is no refusal.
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
PICTURE = ("RESOLUTION", "UPSCALER", "UPSCALER_SCALE", "DLSS_PRESET", "SHARPENING", "SHARPENER", "ANISOTROPY", "FRAME_GENERATION",
           "TEXTURE_DETAIL", "FRAME_RATE")
PREFIXES = ("COGNAC_", "VICTORIA_", "LARP_", "VODKA_")
OPTIONS = "options.ini"          # the profile's options file as the session used it, kept by launch.ps1 since 1.5.0.0
NEXT_OPTIONS = "settings.ini"    # the same of Cognac Next: the file its runtime read, with VODKA's names of the rows
# Rows of it that change the work or its pacing and not the picture.
NOT_PICTURE = ("pipeline_prewarm", "texture_pace", "texture_upgrades_a_frame", "game_clock", "frame_rate", "layer_mips_off_thread",
               "async_compute_enabled")
# Rows of the layer whose value here says what no row says, in both runtimes: the launcher writes them at that value too.
UNSAID = {"anisotropy_all": "off", "dlss_reactive_mask": "off", "game_clock": "off", "layer_mips_off_thread": "off",
          "pipeline_prewarm": "off", "texture_pace": "off", "upscaler_sharpener": "nis"}
# VODKA's name of a row: the Cognac runtime's (runtime-next/package-next.py has the table the other way round).
VODKA_ROWS = {
    "lod_scale": "object_detail_distance", "tex_lod_scale_global": "texture_distance_all",
    "tex_lod_scale_mat_high": "texture_distance_high_mat", "tex_lod_scale_mat_med": "texture_distance_medium_mat",
    "tex_lod_scale_mat_low": "texture_distance_low_mat", "tex_lod_scale_buildings": "texture_distance_buildings",
    "tex_lod_scale_objects": "texture_distance_objects", "tex_lod_scale_hd": "texture_distance_hd_models",
    "tex_lod_scale_orphan_hd": "texture_distance_lone_hd", "tex_lod_scale_lod": "texture_distance_distant",
    "tex_lod_scale_slod1": "texture_distance_far_1", "tex_lod_scale_slod2": "texture_distance_far_2",
    "tex_lod_scale_slod3": "texture_distance_far_3", "tex_lod_scale_slod4": "texture_distance_far_4",
    "max_tex_upgrades_per_frame": "texture_upgrades_a_frame", "decoration_resolution_shift": "decoration_texture_shift",
    "manual_mip_bias": "texture_level_bias", "ped_max_texture_quality": "people_texture_limit",
    "ped_prop_max_texture_quality": "people_props_texture_limit", "vehicle_max_texture_quality": "vehicle_texture_limit",
    "weapon_max_texture_quality": "weapon_texture_limit",
}
# Rows Cognac Next's launch.ps1 writes from a switch (its runtime takes them from the file alone): the switch says it.
SWITCH_ROWS = {"frame_warp": "FRAME_WARP", "neural_rendering": "NEURAL_RENDERING", "ray_reconstruction": "RR", "rain_fix": "RAIN_FIX"}
# The filter of DLSS's picture. The Cognac runtime has a row for it (nis unless it says rcas), Cognac Next a switch,
# which its sessions always have here, at its default too: that is also how the two are told apart below.
SHARPENER_ROW, SHARPENER = "upscaler_sharpener", "SHARPENER"
# The strengths at which the two filters raise the contrast of a fine texture about alike, at a brightness of 0.02, 0.1
# and 0.5: NIS 0.4 by 1.00, 1.13 and 1.57, RCAS 1 by 1.59 at each; RCAS 0.4 by 1.11 only.
ALIKE = {("nis", "0.4"), ("rcas", "1")}
# (key of scene_metrics, title, digits, True when more is better)
FIGURES = (("fps", "FPS", 2, True), ("dense", "FPS without map and pause (frames from 3000 rendering)", 2, True), ("low1", "1 % low, FPS", 2, True), ("low01", "0,1 % low, FPS", 2, True),
           ("p50", "p50, ms", 2, False), ("p95", "p95, ms", 2, False), ("p99", "p99, ms", 2, False),
           ("hitch100", "Frames > 100 ms per minute", 2, False), ("hitch250", "Frames > 250 ms per minute", 2, False),
           ("below20", "lower 20 FPS, %", 1, False))
LEVELS = (("The first frontier: 20 FPS", 20.0, 50.0, 17.0), ("Main objective: 25 FPS", 25.0, 40.0, 20.0),
          ("Further objective: 30 FPS", 30.0, 1000 / 30, 25.0))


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


def _is_on(value: str | None) -> bool:
    return (value or "").strip().lower() not in ("", "0", "off", "false", "no", "default")


def _is_next(run: Path) -> bool:
    """Whether Cognac Next made the session: its launch.ps1 writes the build's name into run.txt."""
    try:
        return bool(re.search(r"(?m)^runtime +Cognac Next\b", (run / "run.txt").read_text(encoding="utf-8-sig", errors="replace")))
    except OSError:
        return False


def _rows(path: Path) -> dict | None:
    """{row: value} of an options file, in the Cognac runtime's names; a later line of a row wins. None without it."""
    try:
        text = path.read_text(encoding="utf-8-sig", errors="replace")
    except OSError:
        return None
    found = {}
    for line in text.splitlines():
        line = line.strip()
        key, separator, value = line.partition("=")
        if separator and line[0] not in "#;[":
            key = key.strip().lower()
            found[VODKA_ROWS.get(key, key)] = value.strip()
    return found


def _not_read(run: Path) -> set:
    """The switches (names without the prefix) that Cognac Next says in its log it has no reader for: such a one was
    set and did nothing."""
    try:
        text = (run / "play.log").read_text(encoding="utf-8-sig", errors="replace")
    except OSError:
        return set()
    said = re.search(r"switches of the launch contract .*?not_read_by_this_runtime=([A-Za-z0-9_ ]+)", re.sub(r"\x1b\[[0-9;]*m", "", text))
    return {name[len(prefix):] for name in (said.group(1).split() if said else ())
            for prefix in PREFIXES if name.startswith(prefix)}


def switches(run: Path) -> dict:
    """{NAME without its prefix: value} of the `set` line of run.txt, as they were in force: a later one of the same
    name wins, as at the start; one without a value was taken away; one the runtime does not read is left out."""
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
    if _is_next(run):
        unread = _not_read(run)
        found = {name: value for name, value in found.items() if name not in unread}
        chosen = found.get(SHARPENER) or (_rows(run / NEXT_OPTIONS) or {}).get(SHARPENER_ROW) or "default"
        found[SHARPENER] = "rcas" if chosen.lower() == "default" else chosen.lower()
    else:
        found.pop(SHARPENER, None)      # no switch of the Cognac runtime's: set there, it does nothing
    return {name: value for name, value in found.items() if value}


def options(run: Path) -> dict | None:
    """{row: value} of the options file the session ran with, in the Cognac runtime's names of the rows, without those
    a switch decides; None when the session kept none."""
    following = _is_next(run)
    found = _rows(run / (NEXT_OPTIONS if following else OPTIONS))
    if found is None:
        return None
    given = switches(run)
    if given.get("SHARPENING"):     # the variable wins over the row in both runtimes
        found.pop("upscaler_sharpening", None)
    if following:
        found.pop(SHARPENER_ROW, None)
        scale = found.get("neural_rendering_scale", "100%").rstrip("%")
        if not _is_on(found.get("neural_rendering")) or scale == given.get("NEURAL_RENDERING_SCALE", "100").rstrip("%"):
            found.pop("neural_rendering_scale", None)
        for row, switch in SWITCH_ROWS.items():
            if row in found and _is_on(found[row]) == _is_on(given.get(switch)):
                del found[row]
    return found


def _said(row: str, value: str | None) -> str | None:
    """A row's value to compare by: None where it says no more than no row would."""
    return None if value is None or value.lower() in ("default", UNSAID.get(row)) else value


def _sharpened(session: dict) -> tuple[str, str]:
    """(the filter DLSS's picture was sharpened with, its strength); with FSR its own filter, the same in both
    runtimes, with neither none."""
    given = session["switches"]
    upscaler = given.get("UPSCALER", "dlss").lower()
    row = _said(SHARPENER_ROW, (session.get("options") or {}).get(SHARPENER_ROW))
    return (upscaler if upscaler != "dlss" else given.get(SHARPENER) or (row or "nis").lower()), given.get("SHARPENING", "")


def _two_runtimes(sessions: list[dict]) -> bool:
    return len({SHARPENER in s["switches"] for s in sessions}) > 1


def between_runtimes(sessions: list[dict]) -> list[str]:
    """What differs between the Cognac runtime and Cognac Next by itself, as lines; none when one made every session."""
    if not _two_runtimes(sessions):
        return []
    lines = ["different: Cognac and Cognac Next"]
    used = {following: sorted({_sharpened(s) for s in sessions if (SHARPENER in s["switches"]) == following}) for following in (False, True)}
    kinds = {name for pairs in used.values() for name, strength in pairs if strength != "0"}
    if len(kinds) > 1:
        told = [f"{title} — " + " and ".join(f"{name.upper()} {strength}".strip() for name, strength in used[following])
                for title, following in (("Cognac", False), ("Cognac Next", True))]
        alike = {pair for pairs in used.values() for pair in pairs} == ALIKE
        lines.append(f"sharpness filters are different: {', '.join(told)}; " + (
            "Similar sharpening strength, but in dark scenes RCAS sharpen" if alike else
            "They have different scales, NIS 0.4 roughly RCAS 1: on one side the picture is softer"))
    return lines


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
    two = _two_runtimes(sessions)
    sharpened = {_sharpened(s) for s in sessions}
    # (With the title's own upscaler nothing is sharpened, whatever the number says.)
    alike = two and sharpened == ALIKE or {name for name, _strength in sharpened} == {"off"}
    for name in names:
        # Only Cognac Next has the switch of the filter: it is compared among its own sessions (between_runtimes).
        own = [s for s in sessions if name in s["switches"]] if two and name == SHARPENER else sessions
        values = [s["switches"].get(name) for s in own]
        if len(set(values)) > 1:
            line = f"{name}: " + ", ".join(f"{s['run'].name} = {v if v is not None else 'not set'}"
                                           for s, v in zip(own, values))
            (picture if name in PICTURE and not (name == "SHARPENING" and alike) else other).append(line)
    kept = [s for s in sessions if s.get("options") is not None]
    for name in sorted({name for s in kept for name in s["options"]}):
        own = [s for s in kept if SHARPENER not in s["switches"]] if two and name == SHARPENER_ROW else kept
        values = [s["options"].get(name) for s in own]
        if len({_said(name, value) for value in values}) > 1:
            line = f"{OPTIONS}, {name}: " + ", ".join(f"{s['run'].name} = {v if v is not None else 'not set'}"
                                                      for s, v in zip(own, values))
            (other if name in NOT_PICTURE else picture).append(line)
    if kept and len(kept) < len(sessions):
        other.append(f"{OPTIONS} not recorded in every run: the lines cannot be compared "
                     f"({', '.join(s['run'].name for s in sessions if s.get('options') is None)})")
    return picture, other


def verdict(a: list[float], b: list[float], more_is_better: bool) -> tuple[float, str]:
    """(median B − median A, words). With repeats on both sides a difference counts only when the ranges of the two
    sides do not overlap; with a single session a side nothing can be said about the spread."""
    delta = statistics.median(b) - statistics.median(a)
    if len(a) < 2 or len(b) < 2:
        return delta, "Unknown spread (run each build 2–3 times)"
    if min(b) <= max(a) and min(a) <= max(b):
        return delta, "within the spread"
    better = (delta > 0) == more_is_better
    return delta, "better" if better else "worse"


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
    lines = ["# Comparison A and B", "",
             "Method tz-1 (tools/analyze_frames.py), scene «world»: The entire world after the first five seconds. "
             "In the median cell by races and in brackets scatter.", "",
             "| Indicator | A | B | Difference B − A | Output |", "|---|---:|---:|---:|---|"]
    for key, title, digits, more in FIGURES:
        left, right = [s[key] for s in a], [s[key] for s in b]
        delta, words = verdict(left, right, more)
        sign = "+" if delta > 0 else ""
        lines.append(f"| {title} | {spread(left, digits)} | {spread(right, digits)} | {sign}{number(delta, digits)} | {words} |")
    lines += ["", "## Thresholds (each race separately))", "", "| Threshold | A | B |", "|---|---|---|"]
    for title, fps, p95, low in LEVELS:
        def passed(sessions):
            good = sum(1 for s in sessions if s["fps"] >= fps and s["p95"] <= p95 and s["low1"] >= low)
            return f"{good} of {len(sessions)}"
        lines.append(f"| {title} (p95 ≤ {number(p95, 2)} ms, 1 % low ≥ {number(low, 0)}) | {passed(a)} | {passed(b)} |")
    lines += ["", "## Runs", "", "| Party | Session | EXE (SHA-256) | One second | Personnel | FPS | Longest shot, ms | Exit code |",
              "|---|---|---|---:|---:|---:|---:|---|"]
    for side, sessions in (("A", a), ("B", b)):
        for s in sessions:
            who = s["identity"]
            lines.append(f"| {side} | {s['run'].name} | {who.get('exe', '—')[:16]} | {number(s['seconds'], 0)} | {s['frames']} |"
                         f" {number(s['fps'], 2)} | {number(s['max'], 0)} | {who.get('exit', '—')} |")
    short = [s["run"].name for s in a + b if s["seconds"] < 150]
    if short:
        lines += ["", f"Short 2,5 minute: {', '.join(short)}. Low interest rates on such races are unreliable."]
    if len(a) < 3 or len(b) < 3:
        lines += ["", "You need at least three comparable side races to confirm."]
    if picture:
        lines += ["", "**The settings of the picture were different:**", ""] + [f"- {line}" for line in picture]
    if other:
        lines += ["", "Other differences in switches:", ""] + [f"- {line}" for line in other]
    notes = between_runtimes(a + b)
    if notes:
        lines += ["", "That the Runtimes are different in themselves:", ""] + [f"- {line}" for line in notes]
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
        say(f"\nRide {index} of {len(order)}: party {side}, {root}\n"
            "Same route, same weather and time of day, 3–5 minutes, then exit.")
        ask("Enter — launch, Ctrl+C — finish. ")
        since = time.time()
        subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                        str(root / "bin" / "launch.ps1"), "-CognacMode", "clear", "-Label", name], cwd=root, check=False)
        run = newest_run(root, name, since)
        try:
            figures = measure(run)
            say(f"  {run.name}: {number(figures['fps'], 2)} FPS, p99 {number(figures['p99'], 1)} ms, "
                f"{number(figures['seconds'], 0)} peacefully")
            done[side].append(run)
        except Refused as err:
            say(f"  run-off: {err}")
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
        print("\ninterrupted", file=sys.stderr)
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
