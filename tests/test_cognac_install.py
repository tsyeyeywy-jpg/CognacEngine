"""Cognac Launcher: the installation, its folders and the settings' format (launcher/cognac/backend/install.py),
and what the card can do with the profile it is given (backend/hardware.py: summarize_capabilities, explain_for).
    python -I tests/test_cognac_install.py -v
No game data and no GPU: the game folder is a temp folder with an empty stand-in for its executable, the package
manifest is a made-up list of two names and sizes, the probe's answers are written out here (as gpu_probe.py prints
them), the drives are temp folders standing in for other drive roots, and the real scripts/play-d3d12.ps1 is only
copied (its presets are read; it never runs here: the -DryRun test is tests/test_cognac_config.py's).
"""
from __future__ import annotations

import importlib.util
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import time
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
BACKEND = ROOT / "launcher" / "cognac" / "backend"
EXE = "game_scarlett_master.exe"


def _load(name: str, path: Path):
    module = sys.modules.get(name)
    if module is not None and Path(getattr(module, "__file__", "")).resolve() == path.resolve():
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = _load("cognac_common", BACKEND / "common.py")
config = _load("cognac_config", BACKEND / "config.py")
hardware = _load("cognac_hardware", BACKEND / "hardware.py")
install = _load("cognac_install", BACKEND / "install.py")
ApiError = common.ApiError

RTX3060 = {"gpus": [{"name": "NVIDIA GeForce RTX 3060", "driver": "32.0.15.6614"}], "ram_gb": 31.9, "cpu": "test",
           "threads": 16, "cores": 8, "commit_free_gb": 40.0}


def make_repo(root: Path, play: bool = True, dlss_sdk: bool = True, features: str = "diagnostics,dlss,mimalloc",
              manifest: dict | None = None) -> Path:
    """A made-up checkout: the real start script (its presets are read), a play build and NVIDIA's DLSS file (empty
    files), and a package manifest of made-up names."""
    repo = root / "repo"
    (repo / "scripts").mkdir(parents=True)
    if (ROOT / "scripts" / "play-d3d12.ps1").is_file():
        shutil.copyfile(ROOT / "scripts" / "play-d3d12.ps1", repo / "scripts" / "play-d3d12.ps1")
    if play:
        target = repo / "d3d12" / "target" / "play"
        target.mkdir(parents=True)
        (target / "leonida.exe").write_bytes(b"\0" * 1024)
        (target / "built-with.txt").write_text(features + "\n", encoding="utf-8")
    if dlss_sdk:
        rel = repo / "d3d12" / "nvidia-sdk" / "DLSS" / "lib" / "Windows_x86_64" / "rel"
        rel.mkdir(parents=True)
        (rel / "nvngx_dlss.dll").touch()
    if manifest is not None:
        (repo / "game").mkdir()
        (repo / "game" / "xbox-9.9.9.9.json").write_text(json.dumps(manifest), encoding="utf-8")
    return repo


FAKE_MANIFEST = {"title": "stand-in", "version": "9.9.9.9", "expected_exe": EXE,
                 "files": {EXE: {"size": 0, "sha256": "0" * 64}, "sub/data.bin": {"size": 5, "sha256": "1" * 64}}}


class Base(unittest.TestCase):
    """A launcher context of its own: a settings folder (its data folder inside), a game folder, a made-up checkout."""

    play = True
    dlss_sdk = True
    manifest: dict | None = FAKE_MANIFEST
    can_run = False

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="cognac-install-"))
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        self.repo = make_repo(self.tmp, play=self.play, dlss_sdk=self.dlss_sdk, manifest=self.manifest)
        self.game = self.tmp / "Game"
        self.game.mkdir()
        (self.game / EXE).touch()
        (self.game / "sub").mkdir()
        (self.game / "sub" / "data.bin").write_bytes(b"12345")
        self.settings = self.tmp / "settings"
        self.ctx = self.context()

    def context(self):
        ctx = common.Context(repo=str(self.repo), settings_dir=str(self.settings), can_run=self.can_run)
        maintenance = _load("cognac_maintenance", BACKEND / "maintenance.py")
        ctx.modules.update(config=config, install=install, maintenance=maintenance)
        ctx.update_settings(game_dir=str(self.game))
        config.remember_facts(ctx, RTX3060)
        return ctx


# ---------------------------------------------------------------- the game folder

class GameFolderTests(Base):
    def test_a_valid_install_has_no_problem_and_its_version_from_the_manifest(self):
        self.assertEqual(install.launch_problems(self.ctx), [])
        report = install.game_report(self.ctx)
        self.assertTrue(report["ok"])
        self.assertIsNone(report["problem"])
        version = report["version"]
        self.assertTrue(version["matched"])
        self.assertEqual((version["present"], version["total"], version["manifest"]), (2, 2, "9.9.9.9"))
        self.assertIn("matches manifest 9.9.9.9", version["verdict"])

    def test_no_game_folder_says_so_and_refuses(self):
        self.ctx.update_settings(game_dir="")
        problems = install.launch_problems(self.ctx)
        self.assertEqual(len(problems), 1)
        self.assertIn("The game folder is not selected", problems[0])
        self.assertIn(EXE, problems[0])

    def test_a_missing_folder_is_named(self):
        gone = self.tmp / "nowhere"
        self.ctx.update_settings(game_dir=str(gone))
        self.assertEqual(install.launch_problems(self.ctx), [f"The game folder does not exist: {gone}."])

    def test_a_folder_without_the_executable_is_not_the_game_folder(self):
        (self.game / EXE).unlink()
        problems = install.launch_problems(self.ctx)
        self.assertEqual(len(problems), 1)
        self.assertIn(f"The game folder has no {EXE}: {self.game}", problems[0])
        self.assertFalse(install.game_report(self.ctx)["ok"])

    def test_an_invalid_install_names_what_is_missing_and_what_differs(self):
        (self.game / "sub" / "data.bin").write_bytes(b"1234567")
        report = install.game_report(self.ctx)
        self.assertTrue(report["ok"])          # the executable is there: a start is not refused for this
        self.assertFalse(report["version"]["matched"])
        self.assertEqual(report["version"]["wrong_size"], ["sub/data.bin"])
        (self.game / "sub" / "data.bin").unlink()
        report = install.game_report(self.ctx)
        self.assertEqual(report["version"]["missing"], ["sub/data.bin"])
        self.assertIn("1 missing", report["version"]["verdict"])

    def test_the_identity_version_of_microsoftgame_config(self):
        (self.game / "MicrosoftGame.Config").write_text(
            '<?xml version="1.0"?>\n<Game configVersion="1">\n  <Identity Name="Stand.In" Publisher="CN=x" '
            'Version="9.9.9.9" />\n</Game>\n', encoding="utf-8")
        self.assertEqual(install.game_report(self.ctx)["identity_version"], "9.9.9.9")
        self.assertIsNone(install.read_identity_version(str(self.tmp)))

    def test_without_a_manifest_the_version_is_not_made_up(self):
        shutil.rmtree(self.repo / "game")
        report = install.game_report(self.ctx)
        self.assertTrue(report["ok"])
        self.assertIsNone(report["version"])

    def test_the_runner_refuses_a_start_with_the_same_words(self):
        runner = _load("cognac_runner", BACKEND / "runner.py")
        (self.game / EXE).unlink()
        self.assertEqual(runner.install_problems(self.ctx), install.launch_problems(self.ctx))
        self.ctx.modules.pop("install")
        self.assertEqual(runner.install_problems(self.ctx), [])


# ---------------------------------------------------------------- the data folder and its drive

class DataFolderTests(Base):
    def test_a_data_folder_that_cannot_be_made(self):
        blocker = self.tmp / "file"
        blocker.write_text("x", encoding="utf-8")
        self.assertIn("is a file", install.data_problem(str(blocker)))
        self.assertEqual(install.data_problem(str(self.tmp / "new" / "deeper")), "")
        self.assertFalse((self.tmp / "new").exists(), "a check makes nothing")

    def test_low_disk_space_stops_under_one_gb_and_warns_under_six(self):
        with mock.patch.object(install, "disk", return_value={"drive": "Q:", "free_gb": 0.5, "total_gb": 100.0}):
            problems = install.launch_problems(self.ctx)
            self.assertEqual(len(problems), 1)
            self.assertIn("has 0.5 GB free — less than 1 GB", problems[0])
            self.assertEqual(install.launch_problems(self.ctx, skip_disk=True), [])
        with mock.patch.object(install, "disk", return_value={"drive": "Q:", "free_gb": 3.0, "total_gb": 100.0}):
            self.assertEqual(install.launch_problems(self.ctx), [])
            self.assertTrue(any("has 3.0 GB free" in w for w in install.warnings(self.ctx)))

    def test_a_cache_on_a_hard_disk_is_warned_of(self):
        drive = install.drive_of(str(self.settings))
        caps = {"drives": [{"drive": drive, "kind": "hdd"}]}
        self.assertTrue(any("HDD" in w for w in install.warnings(self.ctx, caps)))

    def test_folders_name_the_caches_and_never_measure_them_on_a_get(self):
        rows = {row["id"]: row for row in install.folders(self.ctx)}
        data = self.ctx.data_root()
        self.assertEqual(rows["cache"]["path"], os.path.join(data, "cache-2"))
        self.assertEqual(rows["pipelines"]["path"], os.path.join(data, "cache-2", "pipelines"))
        self.assertEqual(rows["saves"]["path"], os.path.join(data, "data"))
        self.assertIn("never touches", rows["dxcache"]["note"])
        self.assertNotIn("bytes", rows["cache"])

    def test_the_old_cache_is_warned_of(self):
        (Path(self.ctx.data_root()) / "cache").mkdir(parents=True)
        self.assertTrue(any("old cache" in w for w in install.warnings(self.ctx)))


class MoveDataTests(Base):
    can_run = True

    def test_a_move_on_one_drive_renames_and_points_launcher_json_there(self):
        source = Path(self.ctx.data_root())
        (source / "cache-2").mkdir(parents=True)
        (source / "cache-2" / "a.bin").write_bytes(b"abc")
        (source / "data").mkdir()
        target = self.tmp / "moved"
        result = install.move_data(self.ctx, str(source), str(target), lambda *a: None)
        self.assertEqual(result["moved_to"], str(target))
        self.assertIsNone(result["old_kept"])
        self.assertEqual((target / "cache-2" / "a.bin").read_bytes(), b"abc")
        self.assertEqual(self.ctx.data_root(), str(target))
        # a restart reads the same folder
        self.assertEqual(self.context().data_root(), str(target))

    def test_a_move_on_another_drive_copies_checks_and_keeps_the_old(self):
        source = Path(self.ctx.data_root())
        (source / "cache-2").mkdir(parents=True)
        (source / "cache-2" / "a.bin").write_bytes(b"abc")
        target = self.tmp / "other"
        with mock.patch.object(install, "_same_volume", return_value=False):
            result = install.move_data(self.ctx, str(source), str(target), lambda *a: None)
        self.assertEqual((target / "cache-2" / "a.bin").read_bytes(), b"abc")
        self.assertTrue(result["old_kept"] and os.path.isdir(result["old_kept"]))
        self.assertFalse(source.exists())

    def test_refusals(self):
        source = Path(self.ctx.data_root())
        source.mkdir(parents=True, exist_ok=True)
        busy = self.tmp / "busy"
        busy.mkdir()
        (busy / "x").touch()
        for target, words in ((source, "same folder"), (source / "inner", "inside"), (busy, "not empty")):
            with self.assertRaises(ApiError) as caught:
                install.move_data(self.ctx, str(source), str(target), lambda *a: None)
            self.assertIn(words, caught.exception.message)
        with self.assertRaises(ApiError):
            install.start_move_data(self.ctx, {})

    def test_the_old_cache_goes_to_quarantine_not_away(self):
        old = Path(self.ctx.data_root()) / "cache"
        old.mkdir(parents=True)
        (old / "x.bin").write_bytes(b"1")
        with self.assertRaises(ApiError):
            install.start_old_cache(self.ctx, {})
        job = install.start_old_cache(self.ctx, {"confirm": True})["job"]
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline and self.ctx.jobs.get(job)["state"] == "running":
            time.sleep(0.05)
        self.assertEqual(self.ctx.jobs.get(job)["state"], "done")
        self.assertFalse(old.exists())
        kept = list((Path(self.ctx.data_root()) / "cache-quarantine").glob("old-cache-*/x.bin"))
        self.assertEqual(len(kept), 1)


# ---------------------------------------------------------------- detection without walking a disk

class DetectTests(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="cognac-detect-"))
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)

    def root(self, letter: str) -> Path:
        root = self.tmp / f"drive-{letter}"
        root.mkdir()
        return root

    def test_games_and_data_on_other_drive_letters(self):
        e, f = self.root("E"), self.root("F")
        (e / "GTA6-Recomp" / "Game").mkdir(parents=True)
        (e / "GTA6-Recomp" / "Game" / EXE).touch()
        (f / "My Vice Copy").mkdir()
        (f / "My Vice Copy" / EXE).touch()
        (f / "Unrelated" / "deep" / "Game").mkdir(parents=True)
        (f / "Unrelated" / "deep" / "Game" / EXE).touch()      # deeper than one level: never looked at
        (f / "LeonidaData" / "cache-2").mkdir(parents=True)
        found = install.detect(roots=[str(e), str(f)], environ={}, local="")
        paths = [g["path"] for g in found["game_dir"]]
        self.assertIn(str(e / "GTA6-Recomp" / "Game"), paths)
        self.assertIn(str(f / "My Vice Copy"), paths)
        self.assertNotIn(str(f / "Unrelated" / "deep" / "Game"), paths)
        self.assertTrue(all(g["exe"] for g in found["game_dir"]))
        self.assertEqual([d["path"] for d in found["data_dir"]], [str(f / "LeonidaData")])
        self.assertTrue(found["data_dir"][0]["cache"])

    def test_the_variable_and_xbox_games(self):
        g = self.root("G")
        (g / "XboxGames" / "Some Title" / "Content").mkdir(parents=True)
        (g / "XboxGames" / "Some Title" / "Content" / EXE).touch()
        named = self.tmp / "named"
        named.mkdir()
        (named / EXE).touch()
        found = install.detect(roots=[str(g)], environ={"VICTORY_GAME_DIR": str(named)}, local="")
        sources = {g_["path"]: g_["source"] for g_ in found["game_dir"]}
        self.assertEqual(sources[str(named)], "variable VICTORY_GAME_DIR")
        self.assertEqual(sources[str(g / "XboxGames" / "Some Title" / "Content")], "XboxGames")

    def test_the_folder_set_is_listed_even_without_the_executable_and_last(self):
        h = self.root("H")
        (h / "gta-copy").mkdir()
        (h / "gta-copy" / EXE).touch()
        set_dir = self.tmp / "set"
        set_dir.mkdir()
        found = install.detect(roots=[str(h)], environ={}, current={"game_dir": str(set_dir)}, local="")
        self.assertEqual([g["exe"] for g in found["game_dir"]], [True, False])

    def test_drive_letters(self):
        self.assertEqual(install.drive_of(r"e:\Games\x"), "E:")
        self.assertEqual(install.drive_of(""), "")


# ---------------------------------------------------------------- the owner's Play-VIctory.cmd

OWNER_CMD = """@echo off
setlocal EnableExtensions
rem a stand-in written by the test, in the shape of the owner's file
if not defined VICTORY_GAME_DIR set "VICTORY_GAME_DIR=%~dp0..\\Game"
if not exist "%VICTORY_GAME_DIR%\\game_scarlett_master.exe" (
  exit /b 2
)
powershell -NoProfile -ExecutionPolicy Bypass -File "{script}" -Game "%VICTORY_GAME_DIR%" -Data "{data}" -Preset rtx3060-next -FpsCap 40 -MoreText "LEONIDA_FPS_CAP_CUTSCENE=25" -Fullscreen -PresentScale fit -Build play
exit /b %errorlevel%
"""


@unittest.skipIf(not (ROOT / "scripts" / "play-d3d12.ps1").is_file(), "needs scripts\\play-d3d12.ps1 of a full Leonida Continued checkout")
class OwnerLaunchTests(Base):
    def write_cmd(self, data: str) -> Path:
        folder = self.tmp / "Launcher"
        folder.mkdir(exist_ok=True)
        path = folder / "Play-VIctory.cmd"
        path.write_text(OWNER_CMD.format(script=self.repo / "scripts" / "play-d3d12.ps1", data=data),
                        encoding="utf-8")
        return path

    def test_the_rtx_optimized_profile_starts_what_play_victory_cmd_starts(self):
        self.write_cmd(self.ctx.data_root())
        found = install.owner_launch(self.ctx)
        self.assertTrue(found["found"])
        self.assertIsNone(found["error"])
        self.assertEqual(found["differences"], [])
        self.assertTrue(found["same"])

    def test_a_different_data_folder_is_named(self):
        self.write_cmd(r"Q:\LeonidaData")
        found = install.owner_launch(self.ctx)
        self.assertFalse(found["same"])
        self.assertEqual([d["switch"] for d in found["differences"]], ["-Data"])
        self.assertEqual(found["differences"][0]["owner"], r"Q:\LeonidaData")

    def test_no_file_no_comparison(self):
        self.assertEqual(install.owner_launch(self.ctx)["found"], False)


class OwnerLaunchWithoutPlayBuildTests(OwnerLaunchTests):
    play = False

    def test_the_rtx_optimized_profile_starts_what_play_victory_cmd_starts(self):
        self.write_cmd(self.ctx.data_root())
        found = install.owner_launch(self.ctx)
        self.assertIsNone(found["same"])
        self.assertIn("no play build", found["error"])

    def test_a_different_data_folder_is_named(self):
        self.skipTest("without a play build there is no command to compare")


# ---------------------------------------------------------------- builds

class BuildTests(Base):
    def test_the_play_build_with_dlss(self):
        found = install.builds(self.ctx)
        self.assertTrue(found["play"]["exe"])
        self.assertTrue(found["play"]["dlss"])
        self.assertFalse(found["diag"]["exe"])
        self.assertTrue(found["dlss_sdk"])
        self.assertFalse(found["streamline"])


class MissingDlssSdkTests(Base):
    dlss_sdk = False

    def test_a_build_without_the_dlss_sdk_says_so(self):
        found = install.builds(self.ctx)
        self.assertFalse(found["dlss_sdk"])
        (self.repo / "d3d12" / "target" / "play" / "built-with.txt").write_text("diagnostics,mimalloc\n",
                                                                               encoding="utf-8")
        self.assertFalse(install.builds(self.ctx)["play"]["dlss"])


# ---------------------------------------------------------------- the settings' format

class FormatTests(Base):
    def test_a_first_start_is_written_as_the_new_format_without_a_backup(self):
        note = install.migrate(self.ctx)
        self.assertIsNone(note["backup"])
        self.assertEqual(self.ctx.read_json(install.FORMAT_STORE, {})["format"], install.FORMAT)
        self.assertEqual(list(self.settings.glob("backup-*")), [])

    def test_a_version_one_folder_is_backed_up_then_migrated_once(self):
        old = {"version": 1, "profile": "balanced", "options": {"fps_cap": 30}, "updated": 1}
        self.ctx.write_json("config", old)
        note = install.migrate(self.ctx, now=1_800_000_000)
        self.assertEqual(note["migrated_from"], 1)
        backup = Path(note["backup"])
        self.assertTrue(backup.name.endswith("-format1"))
        self.assertEqual(json.loads((backup / "config.json").read_text(encoding="utf-8")), old)
        self.assertTrue((backup / "launcher.json").is_file())
        migrated = self.ctx.read_json("config", {})
        self.assertEqual((migrated["version"], migrated["migrated_from"], migrated["profile"]), (2, 1, "balanced"))
        # the graphics module reads the migrated file as it read the old one
        self.assertEqual(config.full_state(self.ctx)["profile"], "balanced")
        # a restart: nothing more to do, no second copy
        again = install.migrate(self.context())
        self.assertIsNone(again["backup"])
        self.assertEqual(len(list(self.settings.glob("backup-*"))), 1)
        self.assertEqual(len(self.ctx.read_json(install.FORMAT_STORE, {})["history"]), 1)

    def test_a_newer_format_is_left_as_it_is(self):
        self.ctx.write_json(install.FORMAT_STORE, {"format": install.FORMAT + 1})
        self.ctx.write_json("config", {"version": 9})
        note = install.migrate(self.ctx)
        self.assertIn("not rewritten", note["error"])
        self.assertEqual(self.ctx.read_json("config", {}), {"version": 9})

    def test_the_module_start_records_what_it_did(self):
        self.ctx.write_json("config", {"version": 1, "profile": "lite", "options": {}, "updated": 1})
        install.start(self.ctx)
        self.addCleanup(install.stop, self.ctx)
        self.assertEqual(install.state(self.ctx)["format"], install.FORMAT)
        self.assertIsNone(install.state(self.ctx)["format_error"])


# ---------------------------------------------------------------- routes

class RouteTests(Base):
    def test_overview_and_use(self):
        routes = install.routes(self.ctx)
        overview = routes[("GET", "/api/install/overview")]({})
        self.assertTrue(overview["can_launch"])
        self.assertEqual(overview["profile"]["id"], config.full_state(self.ctx)["profile"])
        found = routes[("POST", "/api/install/detect")]({})
        self.assertEqual(len(found["game_dir"]), 1)       # a preview looks at its own settings only
        routes[("POST", "/api/install/use")]({"what": "game_dir", "index": 0})
        with self.assertRaises(ApiError) as caught:
            routes[("POST", "/api/install/use")]({"what": "game_dir", "index": 5})
        self.assertEqual(caught.exception.status, 404)

    def test_restart_keeps_the_folders(self):
        other = self.tmp / "Game2"
        other.mkdir()
        (other / EXE).touch()
        self.ctx.update_settings(game_dir=str(other), data_dir=str(self.tmp / "D"))
        install.migrate(self.ctx)
        # a restart: a new context on the same settings folder reads what was kept
        fresh = common.Context(repo=str(self.repo), settings_dir=str(self.settings), can_run=False)
        self.assertEqual(fresh.game_dir(), str(other))
        self.assertEqual(fresh.data_root(), str(self.tmp / "D"))
        self.assertEqual(fresh.read_json(install.FORMAT_STORE, {})["format"], install.FORMAT)


# ---------------------------------------------------------------- the card: capabilities and the profile

def probe_answer(name: str, vram_mb: int, arch: str | None = "ampere", vendor_id: int = 0x10DE, sm: str = "6.8",
                 mesh: int | None = 1, battery: bool = False, drive_kind: str = "nvme", free_gb: float = 300.0,
                 refresh: int = 60) -> dict:
    """What gpu_probe.py prints for one card (its shape, made-up values)."""
    adapter = {"name": name, "vendor_id": vendor_id, "device_id": 0x2504, "dedicated_vram_mb": vram_mb,
               "software": False, "driver_umd": "32.0.15.6614", "driver_nvidia": "566.14" if vendor_id == 0x10DE else None,
               "outputs": [{}], "d3d12": {"feature_level": "12_2", "shader_model": sm,
                                          "mesh_shader_tier": f"{mesh}" if mesh else None, "raytracing_tier": "1.1"}}
    devices = []
    if vendor_id == 0x10DE and arch:
        devices.append({"name": name, "pci_device_id": (0x2504 << 16) | 0x10DE, "architecture": arch,
                        "memory_total_mb": vram_mb, "memory_bus_bits": 192, "memory_clock_max_mhz": 7501})
    return {"probe_version": 1, "read_at": 1_800_000_000, "errors": {},
            "dxgi": {"adapters": [adapter, {"name": "Microsoft Basic Render Driver", "software": True}]},
            "nvml": {"devices": devices, "driver": "566.14"} if devices else {"error": "no NVML"},
            "displays": [{"device": r"\\.\DISPLAY1", "monitor": "Screen", "width": 1920, "height": 1080,
                          "refresh_hz": refresh, "primary": True}],
            "drives": [{"drive": "C:", "kind": drive_kind, "free_gb": free_gb, "total_gb": 1000.0}],
            "power": {"battery": battery, "on_ac": True}, "cpu_features": {"avx2": True, "avx512f": False}}


FACTS = {"cpu": "test", "cores": 8, "threads": 16, "ram_gb": 31.9, "commit_free_gb": 40.0}


class CapabilityTests(unittest.TestCase):
    def explain(self, raw: dict, play: bool = True, facts: dict | None = None) -> dict:
        caps = hardware.summarize_capabilities(raw, facts or FACTS)
        return hardware.explain_for(facts or FACTS, caps, play_build=play)

    def test_rtx_3060_12_gb_gets_the_rtx_optimized_profile_with_the_play_build(self):
        raw = probe_answer("NVIDIA GeForce RTX 3060", 12288)
        caps = hardware.summarize_capabilities(raw, FACTS)
        gpu = caps["gpu"]
        self.assertEqual((gpu["vendor"], gpu["architecture"], gpu["generation"]), ("nvidia", "ampere", "RTX 30"))
        self.assertEqual(gpu["vram_gb"], 12.0)
        self.assertTrue(gpu["dlss"])
        self.assertFalse(gpu["dlss_frame_generation"])
        self.assertEqual(gpu["bandwidth_gbs"], 360)          # 192 bit × 7501 MHz × 2 / 8
        self.assertTrue(all(row["ok"] for row in caps["requirements"] if row["id"] != "x64"))
        explained = self.explain(raw)
        self.assertEqual(explained["profile"], "rtx3060-next")
        self.assertTrue(explained["measured"])
        self.assertEqual(explained["blockers"], [])
        self.assertEqual(self.explain(raw, play=False)["profile"], "rtx3060")

    def test_vram_variants(self):
        for vram_mb, profile in ((8192, "lite"), (6144, "lite"), (4096, "performance"), (16384, "rtx3060-next")):
            with self.subTest(vram_mb=vram_mb):
                self.assertEqual(self.explain(probe_answer("NVIDIA GeForce RTX 3060", vram_mb))["profile"], profile)

    def test_generations_by_what_nvml_says_not_by_the_name(self):
        cases = (("NVIDIA GeForce RTX 2080 Ti", 11264, "turing", "RTX 20", "balanced", False),
                 ("NVIDIA GeForce RTX 4070", 12288, "ada", "RTX 40", "rtx3060-next", True),
                 ("NVIDIA GeForce RTX 5080", 16384, "blackwell", "RTX 50", "rtx3060-next", True))
        for name, vram, arch, gen, profile, framegen in cases:
            with self.subTest(name=name):
                caps = hardware.summarize_capabilities(probe_answer(name, vram, arch=arch), FACTS)
                self.assertEqual(caps["gpu"]["generation"], gen)
                self.assertEqual(caps["gpu"]["dlss_frame_generation"], framegen)
                self.assertEqual(self.explain(probe_answer(name, vram, arch=arch))["profile"], profile)
                self.assertFalse(self.explain(probe_answer(name, vram, arch=arch))["measured"])

    def test_a_laptop_card_suggests_a_lower_cap(self):
        raw = probe_answer("NVIDIA GeForce RTX 3060 Laptop GPU", 6144, battery=True)
        caps = hardware.summarize_capabilities(raw, FACTS)
        self.assertTrue(caps["gpu"]["laptop"])
        explained = self.explain(raw)
        self.assertEqual(explained["suggest"].get("fps_cap"), 30)
        self.assertEqual(explained["profile"], "lite")

    def test_an_unknown_or_other_vendor_card_never_gets_dlss(self):
        raw = probe_answer("AMD Radeon RX 6800", 16384, arch=None, vendor_id=0x1002)
        caps = hardware.summarize_capabilities(raw, FACTS)
        self.assertEqual(caps["gpu"]["vendor"], "amd")
        self.assertFalse(caps["gpu"]["dlss"])
        self.assertFalse(caps["gpu"]["dlss_frame_generation"])
        explained = self.explain(raw)
        self.assertEqual(explained["profile"], "balanced")
        self.assertTrue(any(f["label"] == "DLSS" and f["value"] == 'no' for f in explained["factors"]))
        nothing = hardware.explain_for(FACTS, hardware.summarize_capabilities({"dxgi": {"adapters": []}}, FACTS))
        self.assertEqual(nothing["profile"], "performance")

    def test_requirements_block_an_old_card(self):
        raw = probe_answer("NVIDIA GeForce GTX 1060", 6144, arch=None, sm="6.5", mesh=None)
        explained = self.explain(raw)
        self.assertTrue(any("Mesh" in b for b in explained["blockers"]), explained["blockers"])
        self.assertTrue(any("6.6" in b for b in explained["blockers"]), explained["blockers"])

    def test_hdd_low_disk_and_judder_are_warned_of(self):
        explained = self.explain(probe_answer("NVIDIA GeForce RTX 3060", 12288, drive_kind="hdd", free_gb=3.0,
                                              refresh=60))
        text = " ".join(explained["warnings"])
        self.assertIn("HDD", text)
        self.assertIn("has 3.0 GB free", text)
        self.assertIn("A 40 fps limit", text)

    def test_low_ram_takes_a_lighter_profile(self):
        facts = dict(FACTS, ram_gb=16.0)
        self.assertEqual(self.explain(probe_answer("NVIDIA GeForce RTX 3060", 12288), facts=facts)["profile"], "lite")

    def test_safe_workers(self):
        self.assertEqual(hardware.safe_workers(16, {"commit_free_gb": 40.0}), 14)
        self.assertEqual(hardware.safe_workers(16, {"commit_free_gb": 8.0}), 5)
        self.assertEqual(hardware.safe_workers(4, {}), 2)
        self.assertEqual(hardware.safe_workers(None, {"commit_free_gb": 1.0}), 1)


if __name__ == "__main__":
    unittest.main()
