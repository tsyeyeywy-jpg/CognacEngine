#!/usr/bin/env python3
"""tools/release_gate.py: the checks before a release, from made-up sessions and pictures in the temp folder.

    python -I tests/test_cognac_release_gate.py

No game: the "runtimes" of the driving test are folders whose bin\\launch.ps1 writes a small session and ends.
"""
from __future__ import annotations

import contextlib
import csv
import datetime
import functools
import importlib.util
import io
import json
import random
import struct
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("cognac_release_gate", REPO / "tools" / "release_gate.py")
gate = importlib.util.module_from_spec(spec)
sys.modules["cognac_release_gate"] = gate
spec.loader.exec_module(gate)
HEADER = list(gate.sibling("analyze_frames").SCHEMA)
SETTINGS = ("COGNAC_RESOLUTION=2560x1440 COGNAC_UPSCALER=dlss COGNAC_UPSCALER_SCALE=0.667 COGNAC_DLSS_PRESET=K "
            "COGNAC_SHARPENING=0.4 COGNAC_ANISOTROPY=16x COGNAC_FRAME_GENERATION=off")
BEGAN = datetime.datetime(2026, 12, 16, 10, 0, 0, tzinfo=datetime.timezone.utc)
LOG = """\x1b[2mexe\x1b[0m        Cognac.exe SHA-256 {exe}
gpu        NVIDIA GeForce RTX 3060 (vendor 0x10de, device 0x2504), driver {driver} (NVIDIA 610.88), 12288 MB
console    Xbox Series S
build      Xbox Series master (1.0.2.1)
2026-12-16T10:00:05Z  INFO larp_gpu::host: first upscaler dispatch render=1712x960 upscale=2560x1440
"""


@functools.lru_cache(maxsize=None)
def frames(ms: float, seconds: float, freezes: int) -> tuple[str, str]:
    """(frames.csv, the lines of play.log that carry a frame's number) of a session."""
    count, clock, lines, stream = int(seconds * 1000 / ms), 0, [], io.StringIO()
    writer = csv.DictWriter(stream, HEADER, restval="0")
    writer.writeheader()
    writer.writerow({"frame": 1, "t_us": 0, "interval_us": "", "draws": 0})
    every = count // (freezes + 1)
    for i in range(count):
        us = 400_000 if freezes and i > 300 and i % every == every - 1 and i // every < freezes else int(ms * 1000) + (i % 7) * 40
        clock += us
        writer.writerow({"frame": i + 2, "t_us": clock, "interval_us": us, "draws": 7000})
        if i % 500 == 100:
            moment = BEGAN + datetime.timedelta(microseconds=clock)
            lines.append(f"{moment:%Y-%m-%dT%H:%M:%S.%f}Z  INFO larp_gpu::faults: fault activity frame {i + 2}: bytes")
    return stream.getvalue(), "\n".join(lines)


def session(root: Path, scenario: str, number: int, ms: float, *, seconds: float = 170, freezes: int = 0, exe: str = "A" * 64,
            exit_code: str = "0", log: str = "", settings: str = SETTINGS, driver: str = "32.0.16.1088", label: str = "gate") -> Path:
    """A saved session: even frames of `ms`, `freezes` of 400 ms spread over it."""
    run = root / "logs" / "runs" / f"2026-12-16_{10 + number:02d}-00-00_{label}-{scenario}-{number}"
    run.mkdir(parents=True)
    table, lines = frames(ms, seconds, freezes)
    (run / "frames.csv").write_text(table, encoding="utf-8", newline="")
    (run / "run.txt").write_text(f"label    {label}-{scenario}-{number}\nexe      {exe}\nexit     {exit_code}\nset      {settings}\n",
                                 encoding="utf-8")
    (run / "play.log").write_text(LOG.format(exe=exe, driver=driver) + lines + "\n" + log, encoding="utf-8")
    return run


def png(path: Path, rows: list[bytes], filter_kind: int = 0) -> Path:
    """Gray rows as an RGB picture; filter 0 as the runtime writes it, or Sub/Up/Paeth for the reader's other paths."""
    width, raw, before = len(rows[0]), bytearray(), bytes(3 * len(rows[0]))
    for row in rows:
        line = bytes(v for value in row for v in (value, value, value))
        raw.append(filter_kind)
        for i, value in enumerate(line):
            left, up, corner = (line[i - 3] if i >= 3 else 0), before[i], (before[i - 3] if i >= 3 else 0)
            guess = left + up - corner
            a, b, c = abs(guess - left), abs(guess - up), abs(guess - corner)
            paeth = left if a <= b and a <= c else up if b <= c else corner
            raw.append((value - {0: 0, 1: left, 2: up, 3: (left + up) >> 1, 4: paeth}[filter_kind]) & 255)
        before = line

    def chunk(kind: bytes, body: bytes) -> bytes:
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, len(rows), 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(bytes(raw))) + chunk(b"IEND", b""))
    return path


def enlarged(rows: list[bytes], width: int, height: int) -> list[bytes]:
    """The picture at the size it is shown at (bilinear): an edge of a tile comes out soft and off the whole pixels."""
    def places(size, source):
        found = []
        for i in range(size):
            at = min(max((i + 0.5) * source / size - 0.5, 0.0), source - 1.001)
            found.append((int(at), at - int(at)))
        return found
    across = places(width, len(rows[0]))
    result = []
    for y, part in places(height, len(rows)):
        mixed = [a + (b - a) * part for a, b in zip(rows[y], rows[y + 1])]
        result.append(bytes(int(mixed[x] + (mixed[x + 1] - mixed[x]) * share + 0.5) for x, share in across))
    return result


def street(width: int, height: int, block: int | None = None, depth: int = 5, where=lambda x, y: True, seed: int = 4) -> list[bytes]:
    """A made-up picture: a soft gradient, edges and noise; with `block` a grid of darker tiles laid over a part of it."""
    noise = random.Random(seed)
    tiles = {}
    rows = []
    for y in range(height):
        row = bytearray()
        for x in range(width):
            value = 90 + 40 * x // width + 25 * y // height + (18 if (x // 57 + y // 83) % 2 else 0) + noise.randrange(-1, 2)
            if block and where(x, y):
                tile = (int(x / block), int(y / block))
                if tile not in tiles:
                    tiles[tile] = noise.choice((0, depth, 2 * depth))
                value -= tiles[tile]
            row.append(max(0, min(255, value)))
        rows.append(bytes(row))
    return rows


class Case(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="cognac-gate-")
        self.base = Path(self._tmp.name)
        self.a, self.b = self.base / "old", self.base / "new"

    def tearDown(self):
        self._tmp.cleanup()

    def fill(self, root: Path, times: dict | None = None, **more) -> None:
        """Three sessions of every scenario; `times` overrides the frame time of one scenario's sessions."""
        for scenario in gate.SCENARIOS:
            for i, ms in enumerate((times or {}).get(scenario.key, (50.0, 50.6, 51.2)), 1):
                session(root, scenario.key, i, ms, exe=more.get("exe", ("A" if root == self.a else "B") * 64))

    def judged(self) -> "gate.Result":
        return gate.judge({"A": gate.collect(self.a, [], "gate"), "B": gate.collect(self.b, [], "gate")})


class Verdict(Case):
    def test_the_same_twice_passes_and_names_the_sessions(self):
        self.fill(self.a)
        self.fill(self.b)
        result = self.judged()
        self.assertEqual((result.verdict, result.blocks, result.missing), (gate.PASS, [], []))
        self.assertTrue(all(row[4] in ("без разницы", "не хуже") for row in result.table), result.table)
        log = self.base / "tests.log"
        log.write_text("running 3 tests\ntest result: ok. 3 passed; 0 failed; 0 ignored\n", encoding="utf-8")
        verdict, text = gate.report(result, gate.test_logs([log]), {"A": self.a, "B": self.b})
        self.assertEqual(verdict, gate.PASS)
        self.assertIn("# Проверка перед выпуском: можно выпускать", text)
        self.assertIn("2026-12-16_11-00-00_gate-drive-1", text)
        self.assertIn("1712x960 → 2560x1440", text)

    def test_a_slower_candidate_is_blocked_and_the_spread_is_not(self):
        self.fill(self.a)
        self.fill(self.b, {"drive": (56.0, 56.5, 57.0), "cars": (50.2, 51.0, 51.5)})
        result = self.judged()
        self.assertEqual(result.verdict, gate.BLOCK)
        self.assertTrue(any(line.startswith("Быстрая поездка: FPS в мире хуже") for line in result.blocks), result.blocks)
        self.assertFalse(any(line.startswith("Появление машин") for line in result.blocks), result.blocks)

    def test_a_difference_below_the_floor_does_not_block(self):
        self.fill(self.a, {"drive": (50.0, 50.1, 50.2)})
        self.fill(self.b, {"drive": (50.3, 50.4, 50.5)})     # the ranges part, by 0.6 %
        self.assertEqual(self.judged().verdict, gate.PASS)

    def test_a_freeze_that_repeats_blocks_and_one_does_not(self):
        self.fill(self.a)
        self.fill(self.b)
        for number in (4, 5):
            session(self.b, "indoor", number, 50.5, freezes=1, exe="B" * 64)
        result = self.judged()
        self.assertTrue(any("паузы дольше 250 мс в 2 из 5 заездов кандидата" in line for line in result.blocks), result.blocks)
        other = self.base / "third"
        self.fill(other, exe="B" * 64)
        session(other, "indoor", 4, 50.5, freezes=1, exe="B" * 64)
        self.b = other
        self.assertEqual(self.judged().verdict, gate.PASS)

    def test_crashes_and_a_lost_card_block_the_candidate_and_only_note_the_old_version(self):
        self.fill(self.a)
        self.fill(self.b)
        session(self.b, "drive", 4, 50.5, exe="B" * 64, exit_code="-1073741819")
        session(self.b, "cars", 4, 50.5, exe="B" * 64,
                log="2026-12-16T10:01:00Z  ERROR larp_gpu::host: Present: device removed, 0x887A0005\n")
        session(self.a, "drive", 4, 50.5, exit_code="3")
        result = self.judged()
        self.assertEqual(result.verdict, gate.BLOCK)
        self.assertTrue(any("игра завершилась с кодом -1073741819" in line for line in result.blocks))
        self.assertTrue(any("потеряна видеокарта" in line for line in result.blocks))
        self.assertEqual(len(result.blocks), 2, result.blocks)
        self.assertTrue(any("проверенная версия" in line and "кодом 3" in line for line in result.notes))

    def test_an_error_line_blocks_only_when_the_old_version_never_wrote_it(self):
        self.fill(self.a)
        self.fill(self.b)
        old = "2026-12-16T10:01:00Z  ERROR larp_hle::net: no answer after 12 s\n"
        session(self.a, "drive", 4, 50.5, log=old)
        session(self.b, "drive", 4, 50.5, exe="B" * 64, log=old.replace("12", "40"))
        result = self.judged()
        self.assertEqual(result.verdict, gate.PASS, result.blocks)
        self.assertTrue(any("такая же есть у проверенной версии" in line for line in result.notes))
        session(self.b, "drive", 5, 50.5, exe="B" * 64, log="2026-12-16T10:01:00Z  ERROR larp_gpu::rt: no scratch\nthread 'x' panicked at y\n")
        result = self.judged()
        self.assertEqual(len(result.blocks), 2, result.blocks)

    def test_missing_repeats_and_short_sessions_are_no_pass(self):
        self.fill(self.a)
        for i in (1, 2):
            session(self.b, "drive", i, 50.5, exe="B" * 64)
        session(self.b, "drive", 3, 50.5, seconds=40, exe="B" * 64)
        result = self.judged()
        self.assertEqual(result.verdict, gate.INCOMPLETE)
        self.assertIn("Быстрая поездка: кандидат — 2 из 3 заездов", result.missing)
        self.assertTrue(any("заезд короткий" in line for line in result.notes))

    def test_other_conditions_are_refused(self):
        self.fill(self.a)
        self.fill(self.b)
        session(self.b, "drive", 4, 50.5, exe="B" * 64, driver="32.0.16.1100")
        with self.assertRaisesRegex(gate.Refused, "драйвер"):
            self.judged()
        self.b = self.base / "third"
        self.fill(self.b, exe="B" * 64)
        session(self.b, "drive", 4, 50.5, exe="B" * 64, settings=SETTINGS.replace("0.667", "0.5"))
        with self.assertRaisesRegex(gate.Refused, "UPSCALER_SCALE"):
            self.judged()
        self.b = self.base / "fourth"
        self.fill(self.b, exe="B" * 64)
        session(self.b, "drive", 4, 50.5, exe="C" * 64)
        with self.assertRaisesRegex(gate.Refused, "разными Cognac.exe"):
            self.judged()

    def test_a_session_that_never_reached_the_world_still_tells_how_it_ended(self):
        self.fill(self.a)
        self.fill(self.b)
        run = session(self.b, "drive", 4, 50.5, exe="B" * 64, exit_code="1")
        (run / "frames.csv").write_text(",".join(HEADER) + "\n", encoding="utf-8")
        result = self.judged()
        self.assertTrue(any("игра завершилась с кодом 1" in line for line in result.blocks), result.blocks)

    def test_the_logs_of_the_tests(self):
        def said(text):
            path = self.base / "x.log"
            path.write_text(text, encoding="utf-8")
            blocks, missing, notes = gate.test_logs([path])
            return bool(blocks), bool(missing), notes
        self.assertEqual(said("test result: ok. 5 passed; 0 failed\ntest result: ok. 7 passed; 0 failed\n"), (False, False, ["x.log: 12 тестов, все прошли"]))
        self.assertTrue(said("test result: ok. 5 passed\ntest result: FAILED. 1 passed; 1 failed\n")[0])
        self.assertTrue(said("error[E0433]: failed to resolve\n")[0])
        self.assertTrue(said("")[0])                                   # an empty log proves nothing
        self.assertEqual(said("Ran 9 tests in 0.1s\n\nOK (skipped=1)\n"), (False, False, ["x.log: 9 тестов, все прошли"]))
        self.assertTrue(said("Ran 9 tests in 0.1s\n\nFAILED (failures=1)\n")[0])
        self.assertTrue(gate.test_logs([])[1])


class TwoRuntimes(Case):
    """The verified Cognac runtime against Cognac Next (runtime-next), each in its own words."""
    GAME = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93"
    COGNAC = f"""build          Xbox Series master ({GAME})
console        Xbox Series S
gpu            NVIDIA GeForce RTX 3060 (vendor 0x10de, device 0x2504), driver 32.0.16.1088 (NVIDIA 610.88), 12113 MB
nvidia         shader heap: 2048 MiB, from the driver profile
2026-12-16T10:00:05.1Z  INFO larp_gpu::pipeline::manifest: pipeline warm manifest: loaded, 79573 entries mode=On
2026-12-16T10:00:06.1Z  INFO larp_gpu::pipeline::make: pipelines: every queued one is made, the title gets its input made=89623 created_without_blob=0 manifest_skipped=79573 shader_cache_hits=19473 shader_cache_misses=0
2026-12-16T10:00:07.1Z  INFO larp_gpu::dlss: upscaler: the title's first upscaler dispatch render=1712x960 upscale=2560x1440 jitter=-0 -0
"""
    NEXT = f"""build          Series X 1.0.2.1 ({GAME})
console        Xbox Series S
gpu            NVIDIA GeForce RTX 3060 (vendor 0x10de, device 0x2504), driver 32.0.16.1088 (NVIDIA 610.88), 12113 MB
2026-12-16T10:00:05.1Z  INFO larp_gpu::pipeline::manifest: pipeline warm manifest: loaded, pipelines with a blob on disk are passed over undescribed entries=79573 file="read" mode=On ms=16
2026-12-16T10:00:06.1Z  INFO larp_gpu::pipeline::blobs: pipelines: startup cache reuse checkpoint="startup" shader_hits=0 shader_misses=0 shader_store_failures=0 loaded_with_blob=0 made_without=0 no_entry=0
2026-12-16T10:00:07.1Z  INFO larp_gpu::dlss: upscaler: the title's first upscaler dispatch render=1712x960 upscale=2560x1440 jitter=-0 -0
2026-12-16T10:00:08.1Z  INFO larp_gpu::pipeline::blobs: pipelines: render phases cache reuse checkpoint="render phases" shader_hits=9120 shader_misses=3 shader_store_failures=0 loaded_with_blob=6000 made_without=2 no_entry=2
"""

    def one(self, root: Path, log: str, *, more: str = "") -> Path:
        run = session(root, "drive", 1 + len(gate.sessions(root, "drive")), 50.0, exe=("A" if root == self.a else "B") * 64)
        clock = "".join(line + "\n" for line in (run / "play.log").read_text(encoding="utf-8").splitlines() if "fault activity" in line)
        (run / "play.log").write_text(log + clock.replace("faults: fault activity frame ", "frametimes: frame times: the log's clock at "
                                                          "a present frame=").replace(": bytes", "") + more, encoding="utf-8")
        if root == self.a:
            (run / "options.ini").write_text("[untested]\nvehicle_texture_limit = ultra\n", encoding="utf-8")
        else:
            said = (run / "run.txt").read_text(encoding="utf-8").replace("SHARPENING=0.4", "SHARPENING=1")
            (run / "run.txt").write_text(said + "runtime  Cognac Next - experimental build of VODKA v0.7.4 (18b1fcf)\n", encoding="utf-8")
            (run / "settings.ini").write_text("[untested]\nvehicle_max_texture_quality = ultra\n[picture]\nframe_warp = off\n", encoding="utf-8")
        return run

    def test_the_conditions_are_read_in_either_runtimes_words(self):
        a, b = gate.conditions(self.one(self.a, self.COGNAC)), gate.conditions(self.one(self.b, self.NEXT))
        for key in ("game", "console", "gpu", "driver", "render", "output", "cache"):
            self.assertEqual(a[key], b[key], key)
        self.assertEqual((a["game"], a["cache"], a["render"], a["output"]), (self.GAME, "прогрет", "1712x960", "2560x1440"))
        self.assertEqual(b["errors"], [])
        cold = self.NEXT.replace("shader_hits=9120 shader_misses=3", "shader_hits=40 shader_misses=9083")
        self.assertEqual(gate.conditions(self.one(self.b, cold))["cache"], "холодный")
        cold = self.NEXT.replace("made_without=2 ", "made_without=5200 ")
        self.assertEqual(gate.conditions(self.one(self.b, cold))["cache"], "холодный")
        anew = self.NEXT.replace("loaded, pipelines with a blob on disk are passed over undescribed entries=79573", "no entries")
        self.assertEqual(gate.conditions(self.one(self.b, anew))["cache"], "прогрет, список прогрева составлен заново")
        lost = ("2026-12-16T10:01:00.1Z ERROR larp_gpu::host: host GPU device removed after a submission of 3 lists; device removed: "
                "The GPU device instance has been suspended. (0x887A0005)\n")
        self.assertTrue(gate.conditions(self.one(self.b, self.NEXT, more=lost))["lost_card"])

    def test_they_are_compared_as_one_picture_and_the_sharpener_is_noted(self):
        for _number in range(3):
            self.one(self.a, self.COGNAC)
            self.one(self.b, self.NEXT)
        result = self.judged()
        self.assertEqual(result.blocks, [])
        self.assertTrue(any(row[0] == "Быстрая поездка" for row in result.table), result.table)
        self.assertIn("рантаймы разные: Cognac и Cognac Next", result.notes)
        self.assertTrue(any("Cognac — NIS 0.4, Cognac Next — RCAS 1" in line for line in result.notes), result.notes)
        self.one(self.b, self.NEXT.replace(self.GAME, "0" * 64))
        with self.assertRaisesRegex(gate.Refused, "сборка игры"):
            self.judged()

    def test_the_clock_of_the_log_is_found_in_cognac_nexts_lines(self):
        run = self.one(self.b, self.NEXT)
        rows = gate.sibling("analyze_frames").load_rows(run / "frames.csv").rows
        self.assertAlmostEqual(gate.clock_offset(run, rows), BEGAN.timestamp(), delta=0.002)

    def test_the_words_are_those_of_the_sources(self):
        """What the tools look for is still written by the runtimes, and at a level a release build logs."""
        for rel, pattern in (
                ("runtime-next/apps/larp/src/run.rs", r'println!\("build          \{\} \(\{hash\}\)"'),
                ("runtime-next/apps/larp/src/run.rs", r'println!\("console        \{\}"'),
                ("runtime-next/package/bin/launch.ps1", r'"runtime  \$buildName"'),
                ("runtime-next/package-next.py", r'rt\["BUILD\.txt"\] = \(\n\s*f"Cognac Next - '),
                ("runtime-next/apps/larp/src/cognac.rs", r"not_read_by_this_runtime = %.*\n\s*\"Cognac Next: COGNAC_\* switches of the launch contract\""),
                ("runtime-next/crates/larp-gpu/src/dlss.rs", r"tracing::info!\(\n\s*render = [^;]*?upscale = [^;]*?the title's first upscaler dispatch"),
                ("runtime-next/crates/larp-gpu/src/frametimes.rs", r"tracing::info!\(frame[^;]*?the log's clock at a present"),
                ("runtime-next/crates/larp-gpu/src/pipeline/blobs.rs", r"tracing::info!\(\n\s*checkpoint,\n\s*shader_hits = [^;]*?made_without = [^;]*?cache reuse"),
                ("runtime-next/crates/larp-gpu/src/pipeline/manifest.rs", r"tracing::info!\([^;]*?pipeline warm manifest: no entries"),
                ("runtime-next/crates/larp-gpu/src/host.rs", r"; device removed: \{e\}"),
                ("runtime-src/crates/larp-gpu/src/dlss.rs", r"tracing::info!\(\n\s*render = [^;]*?upscale = [^;]*?the title's first upscaler dispatch"),
                ("runtime-src/crates/larp-gpu/src/pipeline/make.rs", r"created_without_blob = [^;]*?shader_cache_hits,[^;]*?every queued one is made")):
            with self.subTest(file=rel, words=pattern):
                self.assertRegex((REPO / rel).read_text(encoding="utf-8").replace("\r\n", "\n"), pattern)


class Turn(Case):
    def test_the_way_of_the_camera_is_the_same_every_time_and_comes_back_to_rest(self):
        steps, phases = gate.turn_steps()
        self.assertEqual(steps, gate.turn_steps()[0])
        self.assertEqual(steps, sorted(steps, key=lambda s: s[0]))
        self.assertEqual(phases[-1].end, 100.0)
        for before, after in zip(phases, phases[1:]):
            self.assertEqual(before.end, after.start)
        for phase in phases:                                           # the stick is at rest at the end of every phase
            last = [what for at, what in steps if at < phase.end]
            self.assertTrue(not last or last[-1] == "stick r 0 0", phase.name)

    def test_the_phases_are_found_by_the_clock_of_the_log(self):
        run = session(self.a, "turn", 1, 50.0)
        rows = gate.sibling("analyze_frames").load_rows(run / "frames.csv").rows
        self.assertAlmostEqual(gate.clock_offset(run, rows), BEGAN.timestamp(), delta=0.002)
        self.assertEqual(gate.phase_frames(run, rows, gate.turn_steps()[1]), {})      # no moment written: no phases
        (run / "steps.json").write_text(json.dumps({"began": BEGAN.timestamp() + 40.0}), encoding="utf-8")
        phases = gate.phase_frames(run, rows, gate.turn_steps()[1])
        first = phases["стоим, первый проход"]
        self.assertAlmostEqual(first[0].t_us / 1e6, 40.0, delta=0.06)
        self.assertAlmostEqual(len(phases["медленно вправо, первый проход"]), 15 * 1000 / 50.1, delta=3)
        self.assertEqual(len(gate.measure(run, gate.BY_KEY["turn"])["phases"]), 10)

    def test_a_phase_that_got_worse_blocks_although_the_whole_session_hardly_moved(self):
        self.fill(self.a)
        self.fill(self.b)
        began = BEGAN.timestamp() + 40.0
        for root, slow in ((self.a, 50_000), (self.b, 80_000)):
            for run in gate.sessions(root, "turn"):
                (run / "steps.json").write_text(json.dumps({"began": began}), encoding="utf-8")
                lines = (run / "frames.csv").read_text(encoding="utf-8").splitlines()
                at = HEADER.index("interval_us")
                for i in (1270, 1275, 1280, 1285):                     # inside the fast turn of the first pass
                    cells = lines[i].split(",")
                    cells[at] = str(slow)
                    lines[i] = ",".join(cells)
                (run / "frames.csv").write_text("\n".join(lines) + "\n", encoding="utf-8")
        result = self.judged()
        self.assertTrue(any("быстро влево, первый проход: p99 хуже" in line for line in result.blocks), result.blocks)
        self.assertFalse(any("резкие развороты" in line for line in result.blocks), result.blocks)

    def test_the_steps_are_written_at_their_moments(self):
        live, clock, waits = self.base / "turn.steps", [100.0], []
        live.write_text("", encoding="ascii")

        def wait(seconds):
            waits.append(seconds)
            clock[0] += seconds

        began = gate.play_steps(live, [(0.0, "stick r 1 0"), (2.5, "stick r 0 0"), (4.0, "stick r -1 0")], wait, lambda: clock[0])
        self.assertEqual((began, waits), (100.0, [2.5, 1.5]))
        self.assertEqual(live.read_bytes(), b"stick r 1 0\nstick r 0 0\nstick r -1 0\n")


class Driving(Case):
    def test_a_session_is_started_driven_and_marked(self):
        calls, said = [], []

        class Process:
            def __init__(self, root, label, sets):
                calls.append((root, label, sets))
                self.run = root / "logs" / "runs" / f"2026-12-16_11-00-00_{label}"
                self.run.mkdir(parents=True)

            def wait(self):
                return 0

        played = []
        code = gate.session(self.a, gate.BY_KEY["turn"], "gate-turn-1", ["X=1"], ask=lambda _t: "", say=said.append,
                            starter=Process, player=lambda live, steps: played.append((live.is_file(), len(steps))) or 1234.5,
                            wait=lambda _s: None)
        self.assertEqual(code, 0)
        root, label, sets = calls[0]
        self.assertEqual((root, label), (self.a, "gate-turn-1"))
        self.assertEqual(sets[0], "X=1")
        self.assertTrue(sets[1].startswith("COGNAC_INPUT_LIVE=") and sets[1].endswith("gate-turn-1.steps"))
        self.assertEqual(played, [(True, len(gate.turn_steps()[0]))])
        self.assertEqual(json.loads((self.a / "logs/runs/2026-12-16_11-00-00_gate-turn-1/steps.json").read_text())["began"], 1234.5)
        self.assertFalse((self.a / "logs" / "gate-turn-1.steps").exists())
        self.assertEqual(gate.next_number(self.a, "turn", "gate"), 2)

    def test_both_sides_alike_over_the_evening(self):
        self.assertEqual(gate.order(3), "ABBABA")
        for repeats in range(1, 7):
            self.assertEqual(gate.order(repeats).count("A"), repeats)
            self.assertEqual(gate.order(repeats).count("B"), repeats)

    def test_a_folder_that_is_no_runtime_is_refused_before_anything_starts(self):
        self.a.mkdir()
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as err:
            code = gate.main(["run", "--baseline", str(self.a), "--candidate", str(self.b)])
        self.assertEqual(code, gate.REFUSED)
        self.assertIn("не рантайм Cognac", err.getvalue())

    def test_the_whole_check_from_the_command_line(self):
        self.fill(self.a)
        self.fill(self.b)
        out = self.base / "report" / "gate.md"
        with contextlib.redirect_stdout(io.StringIO()) as said:
            code = gate.main(["check", "--baseline", str(self.a), "--candidate", str(self.b), "--out", str(out)])
        self.assertEqual(code, gate.INCOMPLETE)                        # no pictures, no test logs: not a pass
        self.assertIn("данных не хватает", said.getvalue())
        self.assertIn("контрольные снимки не сделаны", out.read_text(encoding="utf-8"))


class Pictures(Case):
    RENDER = (426, 240)          # a small stand-in for 1712x960 shown at 2560x1440: the same 1.5 times
    SIZE = (640, 360)

    def test_every_filter_of_a_png_reads_the_same(self):
        rows = street(48, 20)
        for kind in range(5):
            with self.subTest(filter=kind):
                picture = gate.read_png(png(self.base / f"{kind}.png", rows, kind))
                self.assertEqual((picture.width, picture.height, picture.green), (48, 20, rows))
        (self.base / "no.png").write_bytes(b"GIF89a")
        with self.assertRaises(gate.Refused):
            gate.read_png(self.base / "no.png")

    def shown(self, **more) -> "gate.Picture":
        """A street drawn at the game's size and enlarged to the screen's."""
        return gate.Picture(*self.SIZE, enlarged(street(*self.RENDER, **more), *self.SIZE))

    def test_the_grid_of_square_shadows_is_seen_and_a_clean_street_is_not(self):
        for seed in (4, 5, 6):
            with self.subTest(seed=seed):
                self.assertLess(gate.picture_figures(self.shown(seed=seed), self.RENDER)["blocks"], 0.4)
                tiled = gate.picture_figures(self.shown(block=16, where=lambda x, y: x >= 213, seed=seed), self.RENDER)
                self.assertGreater(tiled["blocks"], 0.8)
                self.assertEqual(tiled["blocks_at"][0], 320)
                # A grid of another size (a tiled floor, a brick wall) is no match for the lighting's.
                self.assertLess(gate.picture_figures(self.shown(block=23, seed=seed), self.RENDER)["blocks"], 0.8)

    def test_an_edge_one_pixel_off_the_grid_is_on_it_whatever_the_rounding(self):
        period, lines = 24.0, 240
        for shift in (-1, 0, 1):
            profile = [6.0 if (i + 1 - shift) % 24 == 0 else 0.5 for i in range(lines)]
            self.assertGreater(gate._grid_score(profile, 0, period), 0.8, shift)
        self.assertEqual(gate._grid_score([6.0 if (i + 1) % 24 == 12 else 0.5 for i in range(lines)], 0, period), 0.0)

    def test_black_and_white_blocks_and_detail(self):
        rows = [bytes([0] * 64 + [255] * 64 + [120] * 192) for _ in range(240)]
        found = gate.picture_figures(gate.Picture(320, 240, rows))
        self.assertAlmostEqual(found["black"], 20.0, delta=0.1)
        self.assertAlmostEqual(found["white"], 20.0, delta=0.1)
        sharp = street(320, 240)
        soft = [bytes((row[max(0, x - 1)] + 2 * row[x] + row[min(319, x + 1)]) // 4 for x in range(320)) for row in sharp]
        self.assertGreater(gate.picture_figures(gate.Picture(320, 240, sharp))["detail"],
                           1.2 * gate.picture_figures(gate.Picture(320, 240, soft))["detail"])

    def test_the_owners_word_decides_and_the_figures_only_point(self):
        for side, picture in (("A", self.shown()), ("B", self.shown(block=16))):
            (self.base / side).mkdir()
            png(self.base / side / "frame-100.png", picture.green)
        pairs = [("резкие развороты", self.base / "A" / "frame-100.png", self.base / "B" / "frame-100.png")]
        page = gate.picture_page(pairs, self.base)
        self.assertIn("A/frame-100.png", page.read_text(encoding="utf-8"))
        (self.base / "pictures.json").write_text(json.dumps({"render": list(self.RENDER), "pairs": [
            {"name": "резкие развороты", "a": "A/frame-100.png", "b": "B/frame-100.png"}]}), encoding="utf-8")
        blocks, missing, notes = gate.picture_check(self.base)
        self.assertEqual((blocks, len(missing)), ([], 1))
        self.assertTrue(any("видна сетка 16×16" in line for line in notes), notes)
        (self.base / "verdict.txt").write_text("ok\n", encoding="utf-8")
        self.assertEqual(gate.picture_check(self.base)[:2], ([], []))
        (self.base / "verdict.txt").write_text("дефект: квадраты у фонаря\n", encoding="utf-8")
        self.assertEqual(gate.picture_check(self.base)[0], ["дефект на снимках: дефект: квадраты у фонаря"])
        self.assertTrue(gate.picture_check(None)[1])

    def test_the_picture_of_a_phase_is_the_one_nearest_to_its_middle(self):
        run = session(self.a, "turn", 1, 50.0)
        (run / "steps.json").write_text(json.dumps({"began": BEGAN.timestamp() + 40.0}), encoding="utf-8")
        folder = self.base / "shots"
        folder.mkdir()
        for frame in range(0, 3400, 60):
            (folder / f"frame-{frame}.png").write_bytes(b"")
        (folder / "other.png").write_bytes(b"")
        found = gate.captured(folder, run, gate.turn_steps()[1])
        self.assertEqual(len(found), 10)
        middle = (40.0 + 8.0 + 7.5) * 1000 / 50.12
        self.assertLess(abs(int(found["медленно вправо, первый проход"].stem[6:]) - middle), 34)


if __name__ == "__main__":
    unittest.main()
