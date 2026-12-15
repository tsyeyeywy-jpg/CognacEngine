"""Cognac Launcher: the installation, its folders and the settings' format (launcher/cognac/backend/install.py),
and what the card can do with the profile it is given (backend/hardware.py: summarize_capabilities, explain_for).
    python -I tests/test_cognac_install.py -v
No game data and no GPU: the game folder is a temp folder with an empty stand-in for its executable, the package
manifest is a made-up list of two names and sizes, the probe's answers are written out here (as gpu_probe.py prints
them), the drives are temp folders standing in for other drive roots, and the real scripts/play-d3d12.ps1 is only
copied (its presets are read; it never runs here: the -DryRun test is tests/test_cognac_config.py's).
"""
from __future__ import annotations

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import time
import types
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

    def saves_and_caches(self) -> Path:
        source = Path(self.ctx.data_root())
        for name in ("cache-2/a.bin", "data/save.bin", "logs/l.txt"):
            (source / name).parent.mkdir(parents=True, exist_ok=True)
            (source / name).write_bytes(name.encode())
        return source

    def test_a_move_that_fails_on_the_way_is_undone(self):
        source, target = self.saves_and_caches(), self.tmp / "moved"
        before, real = tree_digest(source), os.replace

        def held(a, b):             # the game's log viewer, an editor or an antivirus has a file of logs\\ open
            if Path(a) == source / "logs":
                raise PermissionError(13, "The process cannot access the file")
            return real(a, b)

        with mock.patch.object(install.os, "replace", held), self.assertRaises(ApiError) as caught:
            install.move_data(self.ctx, str(source), str(target), lambda *a: None)
        self.assertIn("Everything is where it was", caught.exception.message)
        self.assertEqual(tree_digest(source), before)
        self.assertEqual(os.listdir(target), [])
        self.assertEqual(self.ctx.data_root(), str(source))
        # cancelled half way: the same
        def cancel(done, total, text):
            if done == 2:
                raise common.JobCancelled()
        with self.assertRaises(common.JobCancelled):
            install.move_data(self.ctx, str(source), str(target), cancel)
        self.assertEqual(tree_digest(source), before)
        # and when launcher.json cannot be written, on one drive and after a copy to another
        for same in (True, False):
            place = self.tmp / f"moved-{same}"
            with mock.patch.object(self.ctx, "update_settings", side_effect=OSError(5, "I/O error")), \
                    mock.patch.object(install, "_same_volume", return_value=same), self.assertRaises(ApiError):
                install.move_data(self.ctx, str(source), str(place), lambda *a: None)
            self.assertEqual(tree_digest(source), before)

    def test_what_could_not_be_put_back_is_named(self):
        source, target = self.saves_and_caches(), self.tmp / "moved"
        real = os.replace

        def held(a, b):
            if Path(a) == source / "logs" or Path(b) == source / "data":
                raise PermissionError(13, "The process cannot access the file")
            return real(a, b)

        with mock.patch.object(install.os, "replace", held), mock.patch.object(install.traceback, "print_exc"), \
                self.assertRaises(ApiError) as caught:
            install.move_data(self.ctx, str(source), str(target), lambda *a: None)
        self.assertIn(str(target / "data"), caught.exception.message)
        self.assertIn(str(source), caught.exception.message)

    def test_the_game_started_while_the_dialog_was_open(self):
        self.saves_and_caches()
        games = iter((False, True))
        self.ctx.game_running = lambda: next(games)
        self.ctx.pick_folder = lambda *a: str(self.tmp / "moved")
        with self.assertRaises(ApiError) as caught:
            install.start_move_data(self.ctx, {"confirm": True})
        self.assertEqual(caught.exception.status, 409)
        self.assertFalse(self.ctx.jobs.running())

    def test_no_start_while_the_folder_is_moved(self):
        self.assertEqual(install.launch_problems(self.ctx), [])
        self.ctx.jobs.running = lambda name=None: name == install.MOVE_JOB
        self.assertTrue(any("moved right now" in problem for problem in install.launch_problems(self.ctx)))
        with self.assertRaises(ApiError):
            install.start_old_cache(self.ctx, {"confirm": True})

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
        # The older data folder is recognised where it is (first: it holds a cache); each root is also a place
        # where a CognacData folder can be made, and nothing is made by looking.
        self.assertEqual([d["path"] for d in found["data_dir"]],
                         [str(f / "LeonidaData"), str(e / "CognacData"), str(f / "CognacData")])
        older = found["data_dir"][0]
        self.assertTrue(older["cache"])
        self.assertEqual((older["kind"], older["exists"]), ("older", True))
        self.assertIn("older data folder", older["source"])
        self.assertEqual([(d["kind"], d["exists"]) for d in found["data_dir"][1:]], [("cognac", False)] * 2)
        self.assertFalse((e / "CognacData").exists())

    def test_cognacdata_places_and_the_older_names(self):
        e, f, local = self.root("E"), self.root("F"), self.root("Local")
        (e / "LeonidaData").mkdir()                              # an older folder with nothing in it yet
        (f / "CognacData" / "cache-2").mkdir(parents=True)       # a CognacData folder already there
        (local / "Leonida" / "d3d12" / "data").mkdir(parents=True)   # the old default, with saves
        found = install.detect(roots=[str(e), str(f)], environ={}, local=str(local))
        rows = {d["path"]: d for d in found["data_dir"]}
        self.assertEqual([d["path"] for d in found["data_dir"]][0], str(f / "CognacData"))   # the one with a cache
        self.assertEqual(rows[str(f / "CognacData")]["kind"], "cognac")
        self.assertEqual(rows[str(e / "LeonidaData")]["kind"], "older")
        old_default = rows[str(local / "Leonida" / "d3d12")]
        self.assertEqual((old_default["kind"], old_default["saves"]), ("older", True))
        self.assertIn("older default", old_default["source"])
        new_default = rows[str(local / "CognacData")]
        self.assertEqual((new_default["kind"], new_default["exists"]), ("cognac", False))
        self.assertIn("default of a new install", new_default["source"])
        self.assertEqual(rows[str(e / "CognacData")]["exists"], False)
        # without the old default on the disk it is not listed (it is nothing a new install would use)
        shutil.rmtree(local / "Leonida")
        found = install.detect(roots=[], environ={}, local=str(local))
        self.assertEqual([d["path"] for d in found["data_dir"]], [str(local / "CognacData")])

    def test_the_folder_in_use_is_listed_with_its_kind(self):
        local = self.root("Local")
        custom = self.tmp / "My Data"
        found = install.detect(roots=[], environ={}, current={"game_dir": "", "data_dir": str(custom)}, local="")
        self.assertEqual([(d["path"], d["kind"], d["source"]) for d in found["data_dir"]],
                         [(str(custom), "other", "selected now")])
        # no data folder in launcher.json: the core's fallback is in use, the old default (an older folder)
        found = install.detect(roots=[], environ={}, current={"game_dir": "x", "data_dir": ""}, local=str(local))
        in_use = [d for d in found["data_dir"] if d["source"] == "selected now"]
        self.assertEqual([(d["path"], d["kind"]) for d in in_use], [(str(local / "Leonida" / "d3d12"), "older")])

    def test_the_kind_of_a_data_folder(self):
        local = str(self.tmp / "Local")
        self.assertEqual(install.data_kind(r"E:\CognacData", local), "cognac")
        self.assertEqual(install.data_kind(r"e:\games\cognacdata" + "\\", local), "cognac")
        self.assertEqual(install.data_kind(r"E:\LeonidaData", local), "older")
        self.assertEqual(install.data_kind(os.path.join(local, "Leonida", "d3d12"), local), "older")
        self.assertEqual(install.data_kind(os.path.join(local, "Leonida", "d3d12"), ""), "other")
        self.assertEqual(install.data_kind(r"E:\My Data", local), "other")
        self.assertEqual(install.default_data_dir(local), os.path.join(local, "CognacData"))
        self.assertEqual(install.default_data_dir(""), "")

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


# ---------------------------------------------------------------- CognacData: the data folder of a new install

def tree_digest(folder: Path) -> dict:
    """{relative path: (size, SHA-256)} of every file under a folder, and its empty folders: what a copy must equal
    and what an untouched folder still is. Read here, by the test itself."""
    out = {}
    for path in sorted(folder.rglob("*")):
        name = path.relative_to(folder).as_posix()
        if path.is_file():
            data = path.read_bytes()
            out[name] = (len(data), hashlib.sha256(data).hexdigest())
        elif not any(path.iterdir()):
            out[name + "/"] = None
    return out


def fill_data_folder(folder: Path, save: bytes = b"save one") -> None:
    """A stand-in data folder: caches (one file larger than a read block), saves, the title's settings, an empty
    folder and an empty file."""
    (folder / "cache-2" / "pipelines").mkdir(parents=True)
    (folder / "cache-2" / "shader.bin").write_bytes(b"shader" * 4000)
    (folder / "cache-2" / "pipelines" / "pso.bin").write_bytes(bytes(range(256)) * 5000)
    (folder / "data" / "7952987A").mkdir(parents=True)
    (folder / "data" / "7952987A" / "save-01.dat").write_bytes(save)
    (folder / "data" / "7952987A" / "settings-ab.ini").write_text("[graphics]\nquality=2\n", encoding="utf-8")
    (folder / "data" / "empty").mkdir()
    (folder / "notes.txt").write_bytes(b"")


class CognacDataBase(Base):
    """An older data folder in use on a stand-in drive (drive-E\\LeonidaData) and nothing of this PC: the drive roots
    and the %LOCALAPPDATA% the module and the core look at are temp folders."""

    can_run = True

    def setUp(self):
        super().setUp()
        self.e, self.f, self.local = (self.tmp / name for name in ("drive-E", "drive-F", "Local"))
        for folder in (self.e, self.f, self.local):
            folder.mkdir()
        for patch in (mock.patch.dict(os.environ, {"LOCALAPPDATA": str(self.local)}),
                      mock.patch.object(install, "_scope", return_value=([str(self.e), str(self.f)], str(self.local)))):
            patch.start()
            self.addCleanup(patch.stop)
        self.addCleanup(self.make_writable)
        self.old = self.e / "LeonidaData"
        self.new = self.e / "CognacData"
        fill_data_folder(self.old)
        self.ctx.update_settings(data_dir=str(self.old))
        self.before = tree_digest(self.old)
        self.routes = install.routes(self.ctx)

    def make_writable(self):
        for path in self.tmp.rglob("*"):
            if path.is_file() and not os.access(path, os.W_OK):
                os.chmod(path, stat.S_IWRITE)

    def post(self, action: str, body: dict) -> dict:
        return self.routes[("POST", f"/api/install/{action}")](body)

    def view(self) -> dict:
        return install.migration_view(self.ctx)

    def setting(self) -> str:
        return self.ctx.settings()["data_dir"]

    def start_copy(self, source: Path | None = None, target: Path | None = None) -> str:
        """Starts the copy of an offered older folder to an offered place (the first of each when not named), as
        the page does: by the ids of the module's own lists."""
        sources = self.view()["sources"]
        chosen = next(row for row in sources if source is None or row["path"] == str(source))
        place = next(row for row in chosen["targets"] if target is None or row["path"] == str(target))
        answer = self.post("migrate-data", {"confirm": True, "source": chosen["id"], "target": place["id"]})
        self.assertEqual((answer["from"], answer["to"]), (chosen["path"], place["path"]))
        return answer["job"]

    def copy(self, source: Path | None = None, target: Path | None = None, expect: str = "done") -> dict:
        job = self.ctx.jobs.wait(self.start_copy(source, target), 120)
        self.assertEqual(job["state"], expect, job)
        return job

    def partial_folders(self) -> list[Path]:
        return sorted(path for path in self.tmp.rglob("*.partial-*") if path.is_dir())

    def assert_nothing_changed(self, setting: str | None = None):
        """The old folder holds what it held, launcher.json names what it named, and no unfinished copy lies about."""
        self.assertEqual(tree_digest(self.old), self.before)
        self.assertEqual(self.setting(), str(self.old) if setting is None else setting)
        self.assertEqual(self.partial_folders(), [])

    def stopping_copy(self, after: int, error: Exception | None = None):
        """A stand-in for the one function that writes a copy: it copies `after` files, then fails."""
        real, copied = install._copy_file, []

        def copy(source, target):
            if len(copied) >= after:
                raise error or OSError(28, "No space left on device")
            copied.append(source)
            return real(source, target)

        return mock.patch.object(install, "_copy_file", side_effect=copy)


class NewInstallTests(CognacDataBase):
    def test_a_new_install_keeps_its_data_in_cognacdata(self):
        shutil.rmtree(self.old)
        self.ctx.update_settings(data_dir="")
        roots = [str(self.e), str(self.f)]
        self.assertEqual(install.new_install_data_dir(self.ctx.settings(), roots, str(self.local)),
                         str(self.local / "CognacData"))
        self.assertEqual(install.adopt_default(self.ctx, roots, str(self.local)), str(self.local / "CognacData"))
        self.assertEqual(self.setting(), str(self.local / "CognacData"))
        self.assertEqual(self.ctx.data_root(), str(self.local / "CognacData"))
        self.assertFalse((self.local / "CognacData").exists(), "the setting is written; the first start makes the folder")
        self.assertEqual(install.launch_problems(self.ctx), [])
        # a restart reads the same folder, and nothing is adopted twice
        self.assertEqual(self.context().data_root(), str(self.local / "CognacData"))
        self.assertIsNone(install.adopt_default(self.ctx, roots, str(self.local)))

    def test_an_install_with_an_older_data_folder_is_left_where_it_is(self):
        self.ctx.update_settings(data_dir="")
        roots = [str(self.e), str(self.f)]
        # <drive>:\LeonidaData exists
        self.assertIsNone(install.adopt_default(self.ctx, roots, str(self.local)))
        self.assertEqual(self.setting(), "")
        # only the old default exists
        (self.local / "Leonida" / "d3d12").mkdir(parents=True)
        self.assertIsNone(install.adopt_default(self.ctx, [str(self.f)], str(self.local)))
        self.assertEqual(self.setting(), "")
        self.assertEqual(self.ctx.data_root(), str(self.local / "Leonida" / "d3d12"))
        # a folder the user chose is never replaced
        custom = self.tmp / "My Data"
        self.ctx.update_settings(data_dir=str(custom))
        self.assertIsNone(install.adopt_default(self.ctx, [], str(self.local)))
        self.assertEqual(self.setting(), str(custom))
        self.assertEqual(tree_digest(self.old), self.before)

    def test_the_start_of_the_module_adopts_for_a_new_install_only(self):
        shutil.rmtree(self.old)
        self.ctx.update_settings(data_dir="")
        install.start(self.ctx)
        self.addCleanup(install.stop, self.ctx)
        self.assertEqual(self.setting(), str(self.local / "CognacData"))
        view = install.overview(self.ctx)
        self.assertEqual(view["migration"]["adopted"], str(self.local / "CognacData"))
        self.assertEqual((view["data"]["kind"], view["data"]["set"]), ("cognac", True))
        self.assertEqual(view["migration"]["sources"], [])
        self.assertTrue(any("New install" in line for line in self.ctx.log_tail()["lines"]))

    def test_a_launcher_json_that_does_not_read_is_no_new_install(self):
        # After a power cut the file can be there and hold zeros: the folder it named is not known any more, and
        # writing another one over it would hide the saves for good.
        shutil.rmtree(self.old)
        for broken in (b"\0" * 200, b'{"data_dir": "F:', b""):
            (self.settings / "launcher.json").write_bytes(broken)
            self.assertIsNone(install.adopt_default(self.ctx, [str(self.e)], str(self.local)))
            self.assertEqual((self.settings / "launcher.json").read_bytes(), broken)

    def test_a_cognac_runtime_keeps_its_saves_itself_and_the_page_says_so(self):
        shutil.rmtree(self.old)
        self.ctx.update_settings(data_dir="")
        root = str(self.tmp / "runtime")
        self.ctx.modules["runtimes"] = types.SimpleNamespace(
            active=lambda ctx: {"adapter": "cognac-package", "path": root})
        install.start(self.ctx)
        self.addCleanup(install.stop, self.ctx)
        view = install.overview(self.ctx)
        self.assertIsNone(view["migration"]["adopted"], "no banner that the saves are in CognacData")
        self.assertEqual(view["data"]["package"], root)
        self.assertEqual(view["data"]["path"], str(self.local / "CognacData"), "the folder of the other runtimes")
        self.ctx.modules["runtimes"] = types.SimpleNamespace(active=lambda ctx: {"adapter": "leonida-play", "path": root})
        view = install.overview(self.ctx)
        self.assertEqual((view["migration"]["adopted"], view["data"]["package"]),
                         (str(self.local / "CognacData"), None))

    def test_a_launcher_with_settings_of_its_own_adopts_nothing_of_this_pc(self):
        # Without the stand-in scope: an isolated launcher (a test, --settings-dir) never looks at the PC's drives
        # or the user's folder by itself.
        mock.patch.stopall()
        self.assertEqual(install._scope(self.ctx), ([], ""))
        self.ctx.update_settings(data_dir=str(self.tmp / "kept"))
        install.start(self.ctx)
        self.addCleanup(install.stop, self.ctx)
        self.assertEqual(self.setting(), str(self.tmp / "kept"))
        self.assertIsNone(install.migration_view(self.ctx)["default"])


class CognacDataCopyTests(CognacDataBase):
    def test_the_offer_for_the_older_folder_in_use(self):
        launcher_json = (self.settings / "launcher.json").read_bytes()
        view = install.overview(self.ctx)
        self.assertEqual((view["data"]["kind"], view["data"]["has_data"]), ("older", True))
        migration = view["migration"]
        self.assertEqual((migration["name"], migration["kind"]), ("CognacData", "older"))
        self.assertIsNone(migration["last"])
        self.assertFalse(migration["rollback"]["available"])
        self.assertEqual(len(migration["sources"]), 1)
        source = migration["sources"][0]
        self.assertEqual((source["path"], source["in_use"], source["has_data"], source["cache"], source["saves"]),
                         (str(self.old), True, True, True, True))
        # beside the older folder first (the suggested place), then the default of a new install, then each drive
        self.assertEqual([place["path"] for place in source["targets"]],
                         [str(self.new), str(self.local / "CognacData"), str(self.f / "CognacData")])
        self.assertEqual([place["suggested"] for place in source["targets"]], [True, False, False])
        self.assertTrue(all(not place["exists"] and not place["has_data"] and place["problem"] is None
                            and isinstance(place["free_gb"], float) for place in source["targets"]))
        # an offer is an offer: looking at it copies nothing, makes nothing and changes no setting
        self.assertEqual((self.settings / "launcher.json").read_bytes(), launcher_json)
        self.assertFalse(self.new.exists())
        self.assert_nothing_changed()

    def test_the_copy_is_verified_then_the_path_is_switched_and_the_old_folder_stays(self):
        calls = []
        real = install.sha256_of

        def spy(path, tick=None):
            calls.append(path)
            return real(path, tick)

        with mock.patch.object(install, "sha256_of", side_effect=spy):
            job = self.copy()
        result = job["result"]
        files = {name: value for name, value in self.before.items() if value is not None}
        self.assertEqual((result["state"], result["switched"]), ("switched", True))
        self.assertEqual((result["from"], result["to"], result["old_kept"]), (str(self.old), str(self.new), str(self.old)))
        self.assertEqual((result["files"], result["bytes"]), (len(files), sum(size for size, _ in files.values())))
        self.assertEqual(result["verified"], {"files": len(files), "bytes": result["bytes"], "algorithm": "sha256"})
        # every file was read back for its SHA-256 on both sides: the source, and its copy before it got its name
        hashed_old = {Path(path).relative_to(self.old).as_posix() for path in calls
                      if Path(path).is_relative_to(self.old)}
        hashed_copy = {Path(*Path(path).relative_to(self.e).parts[1:]).as_posix() for path in calls
                       if ".partial-" in path}
        self.assertEqual(hashed_old, set(files))
        self.assertEqual(hashed_copy, set(files))
        self.assertEqual(len(calls), 2 * len(files))
        # the copy is what the old folder is (read here by the test itself), the empty folder too
        self.assertEqual(tree_digest(self.new), self.before)
        # the path was switched, and a restart reads it
        self.assertEqual(self.ctx.data_root(), str(self.new))
        self.assertEqual(self.context().data_root(), str(self.new))
        # the old folder is intact: nothing deleted, renamed or changed, and no unfinished copy is left
        self.assert_nothing_changed(setting=str(self.new))
        self.assertEqual(sorted(path.name for path in self.e.iterdir()), ["CognacData", "LeonidaData"])
        view = self.view()
        self.assertEqual((view["kind"], view["sources"]), ("cognac", []))
        self.assertEqual((view["last"]["state"], view["last"]["how"], view["last"]["in_use"]), ("switched", "copied", True))
        self.assertEqual(view["rollback"], {"available": True, "to": str(self.old), "why": None})
        self.assertTrue(any("verified" in line for line in self.ctx.log_tail()["lines"]))
        page = json.loads(common.to_json(install.overview(self.ctx)))       # what the page is sent
        self.assertEqual((page["data"]["path"], page["data"]["kind"]), (str(self.new), "cognac"))
        self.assertEqual((page["migration"]["last"]["files"], page["migration"]["last"]["verified"]["algorithm"]),
                         (len(files), "sha256"))

    def test_the_times_and_the_read_only_mark_of_a_file_are_copied(self):
        save = self.old / "data" / "7952987A" / "save-01.dat"
        os.utime(save, (1_700_000_000, 1_700_000_000))
        os.chmod(save, stat.S_IREAD)
        self.before = tree_digest(self.old)
        self.copy()
        copied = self.new / "data" / "7952987A" / "save-01.dat"
        self.assertEqual(int(copied.stat().st_mtime), 1_700_000_000)
        self.assertFalse(os.access(copied, os.W_OK))
        self.assertEqual(tree_digest(self.new), self.before)

    def test_a_copy_that_differs_from_its_source_is_never_used(self):
        real = install._copy_file

        def damaged(source, target):
            real(source, target)
            if source.endswith("save-01.dat"):
                Path(target).write_bytes(b"save 0ne")            # the same size, other bytes

        with mock.patch.object(install, "_copy_file", side_effect=damaged):
            job = self.copy(expect="failed")
        self.assertIn("save-01.dat", job["error"])
        self.assertIn("SHA-256", job["error"])
        self.assertIn("The unfinished copy was removed", job["error"])
        self.assertFalse(self.new.exists())
        self.assert_nothing_changed()

    def test_a_file_that_cannot_be_read_again_stops_the_copy_from_being_used(self):
        real = install.sha256_of

        def unreadable(path, tick=None):
            if ".partial-" in path and path.endswith("pso.bin"):
                raise PermissionError(13, "Access is denied")
            return real(path, tick)

        with mock.patch.object(install, "sha256_of", side_effect=unreadable):
            job = self.copy(expect="failed")
        self.assertIn(os.path.join("cache-2", "pipelines", "pso.bin") + " could not be read again", job["error"])
        self.assertIn("Access is denied", job["error"])
        self.assertIn("The unfinished copy was removed", job["error"])
        self.assertFalse(self.new.exists())
        self.assert_nothing_changed()

    def test_a_copy_with_a_file_missing_is_never_used(self):
        real = install._copy_file

        def forgetful(source, target):
            if not source.endswith("pso.bin"):
                real(source, target)

        with mock.patch.object(install, "_copy_file", side_effect=forgetful):
            job = self.copy(expect="failed")
        self.assertIn("does not hold the files of the data folder: 4 of 5", job["error"])
        self.assertFalse(self.new.exists())
        self.assert_nothing_changed()

    def test_a_copy_with_a_file_of_another_size_or_a_file_too_many_is_never_used(self):
        real = install._copy_file

        def longer(source, target):
            real(source, target)
            if source.endswith("shader.bin"):
                with open(target, "ab") as f:
                    f.write(b"more")

        def one_more(source, target):
            real(source, target)
            if source.endswith("shader.bin"):
                Path(target).with_name("stray.bin").write_bytes(b"not of the data folder")

        for stand_in, words in ((longer, "shader.bin has another size: 24004 bytes, its source has 24000"),
                                (one_more, "does not hold the files of the data folder: 6 of 5")):
            with mock.patch.object(install, "_copy_file", side_effect=stand_in):
                job = self.copy(expect="failed")
            self.assertIn(words, job["error"])
            self.assertIn("The unfinished copy was removed", job["error"])
            self.assertFalse(self.new.exists())
            self.assert_nothing_changed()

    def test_a_data_folder_that_changes_during_the_copy_is_not_switched_to(self):
        real = install._copy_file

        def game_writes(source, target):
            real(source, target)
            if source.endswith("save-01.dat"):
                (self.old / "data" / "7952987A" / "save-02.dat").write_bytes(b"written while the copy ran")

        with mock.patch.object(install, "_copy_file", side_effect=game_writes):
            job = self.copy(expect="failed")
        self.assertIn("changed while it was being copied", job["error"])
        self.assertIn("The unfinished copy was removed", job["error"])
        self.assertFalse(self.new.exists())
        self.assertEqual(self.setting(), str(self.old))
        self.assertEqual(self.partial_folders(), [])
        # the same when the game is found running at the end, or the setting was changed meanwhile
        (self.old / "data" / "7952987A" / "save-02.dat").unlink()
        calls = []

        def running_at_the_end():
            calls.append(1)
            return len(calls) > 1           # not at the start (the request's own check), running at the end

        with mock.patch.object(self.ctx, "game_running", side_effect=running_at_the_end):
            job = self.copy(expect="failed")
        self.assertIn("The game was started while the data folder was being copied", job["error"])
        self.assertFalse(self.new.exists())
        self.assert_nothing_changed()

        def other_folder_chosen(source, target):
            real(source, target)
            self.ctx.update_settings(data_dir=str(self.tmp / "chosen-meanwhile"))

        with mock.patch.object(install, "_copy_file", side_effect=other_folder_chosen):
            job = self.copy(expect="failed")
        self.assertIn("changed in the settings while the copy ran", job["error"])
        self.assertFalse(self.new.exists())
        self.assertEqual(self.setting(), str(self.tmp / "chosen-meanwhile"), "the user's own choice is not undone")
        self.assertEqual(self.partial_folders(), [])

    def test_saves_and_settings_are_flushed_to_the_disk_and_the_caches_are_not(self):
        flushed = []
        real = install._flush_file

        def spy(path):
            flushed.append(path)
            return real(path)

        with mock.patch.object(install, "_flush_file", side_effect=spy):
            self.copy()
        copies = sorted(Path(*Path(path).relative_to(self.e).parts[1:]).as_posix() for path in flushed
                        if ".partial-" in path)
        # everything outside the cache folders, flushed while it still lay under the copy's unfinished name
        self.assertEqual(copies, ["data/7952987A/save-01.dat", "data/7952987A/settings-ab.ini", "notes.txt"])
        self.assertTrue(install._kept_data(os.path.join("data", "7952987A", "save-01.dat")))
        self.assertTrue(install._kept_data("settings.ini"))
        for name in ("cache-2", "cache", "cache-quarantine", "victory-cache", "Larp-Cache"):
            self.assertFalse(install._kept_data(os.path.join(name, "x.bin")), name)
        # and then the launcher's own two files: what was done, and launcher.json with the new folder
        self.assertEqual([Path(path).name for path in flushed if ".partial-" not in path],
                         ["data-migration.json", "launcher.json"])
        self.assertEqual(tree_digest(self.new), self.before)

    def test_two_folders_are_compared_without_keeping_their_lists(self):
        plan = install._inventory(str(self.old))
        self.assertEqual((len(plan["files"]), plan["bytes"], plan["links"]),
                         (5, sum(v[0] for v in self.before.values() if v), []))
        self.assertEqual(sorted(plan["dirs"]), sorted(os.path.normpath(p) for p in (
            "cache-2", "cache-2/pipelines", "data", "data/7952987A", "data/empty")))
        same = install._compare(str(self.old), plan, times=True)
        self.assertEqual((same["same"], same["files"], same["bytes"], same["at"]), (True, 5, plan["bytes"], None))
        fill_data_folder(self.new)
        os.utime(self.new / "notes.txt", (1_600_000_000, 1_600_000_000))
        self.assertTrue(install._compare(str(self.new), plan, times=False)["same"])
        self.assertFalse(install._compare(str(self.new), plan, times=True)["same"], "written at another time")
        tops = install._tops(install._walk(str(self.new)))
        whole = install.conflict_of(str(self.old), install._tops(install._entries_of(plan)), str(self.new), tops)
        self.assertEqual((whole["same"], whole["both"], whole["only_source"], whole["only_target"]), (True, 3, 0, 0))
        # each of these is seen: an empty folder gone, a file renamed (the same size), a file of another size
        (self.new / "data" / "empty").rmdir()
        self.assertEqual(install._compare(str(self.new), plan, times=False)["at"], "")
        (self.new / "data" / "empty").mkdir()
        (self.new / "notes.txt").rename(self.new / "notes-2.txt")
        self.assertEqual(install._compare(str(self.new), plan, times=False)["at"], "notes-2.txt")
        (self.new / "notes-2.txt").rename(self.new / "notes.txt")
        save = self.new / "data" / "7952987A" / "save-01.dat"
        save.rename(save.with_name("save-10.dat"))
        tops = install._tops(install._walk(str(self.new)))
        rows = {row["name"]: row for row in install.conflict_of(
            str(self.old), install._tops(install._entries_of(plan)), str(self.new), tops)["entries"]}
        saves = {"files": 2, "bytes": sum(v[0] for name, v in self.before.items() if name.startswith("data/") and v)}
        self.assertEqual((rows["data"]["source"], rows["data"]["target"], rows["data"]["same"]),
                         (saves, saves, False), "the same count and size under another name is not the same")
        self.assertTrue(rows["cache-2"]["same"])
        self.assertEqual(install._compare(str(self.tmp / "nothing"), install._empty_inventory(), times=True)["same"],
                         True)
        self.assertFalse(install._compare(str(self.tmp / "nothing"), plan, times=True)["same"])

    def held_copy(self, tries: int):
        """A stand-in for the rename that gives the copy its name: refused `tries` times, as Windows does while an
        antivirus has a file of the folder open."""
        real, refused = os.replace, []

        def replace(a, b):
            if ".partial-" in os.path.basename(str(a)) and os.path.isdir(a) and len(refused) < tries:
                refused.append(a)
                raise PermissionError(13, "Access is denied")
            return real(a, b)

        return mock.patch.object(install.os, "replace", replace), refused

    def test_a_checked_copy_waits_for_a_program_that_reads_it(self):
        patch, refused = self.held_copy(2)
        with patch, mock.patch.object(install.time, "sleep", lambda s: None):
            job = self.copy()
        self.assertEqual(len(refused), 2)
        self.assertEqual(job["result"]["state"], "switched")
        self.assertEqual(self.setting(), str(self.new))
        self.assertEqual(tree_digest(self.new), self.before)

    def test_a_copy_that_stays_held_is_given_up_after_a_while(self):
        patch, refused = self.held_copy(10 ** 9)
        with patch, mock.patch.object(install, "RENAME_PATIENCE", 0.0):
            job = self.copy(expect="failed")
        self.assertEqual(len(refused), 1)
        self.assertIn("Access is denied", job["error"])
        self.assert_nothing_changed()

    def test_a_game_started_while_the_copy_waits_keeps_the_copy_from_being_used(self):
        patch, _refused = self.held_copy(1)
        running = []
        with patch, mock.patch.object(install.time, "sleep", lambda s: running.append(True)), \
                mock.patch.object(self.ctx, "game_running", lambda: bool(running)):
            job = self.copy(expect="failed")
        self.assertIn("The game was started", job["error"])
        self.assert_nothing_changed()

    def test_a_failure_in_the_middle_of_the_copy_leaves_the_old_folder_and_the_setting(self):
        launcher_json = (self.settings / "launcher.json").read_bytes()
        os.chmod(self.old / "cache-2" / "shader.bin", stat.S_IREAD)     # copied first; must not stop the clean-up
        with self.stopping_copy(after=2) as copier:
            job = self.copy(expect="failed")
        self.assertEqual(copier.call_count, 3)                          # two files were copied, the third failed
        # what happened is said: the file it stopped at, the reason, and what was left
        self.assertIn("The copy stopped at", job["error"])
        self.assertIn("save-01.dat", job["error"])
        self.assertIn("No space left on device", job["error"])
        self.assertIn("The unfinished copy was removed", job["error"])
        self.assertIn(str(self.old), job["error"])
        # the old folder and the setting are exactly as they were; nothing is left of the copy
        self.assertEqual((self.settings / "launcher.json").read_bytes(), launcher_json)
        self.assertEqual(self.ctx.data_root(), str(self.old))
        self.assertFalse(self.new.exists())
        self.assertEqual(sorted(path.name for path in self.e.iterdir()), ["LeonidaData"])
        self.assert_nothing_changed()
        view = self.view()
        self.assertEqual((view["last"]["state"], view["last"]["error"], view["last"]["partial"]),
                         ("failed", job["error"], None))
        self.assertFalse(view["rollback"]["available"])
        self.assertEqual([row["path"] for row in view["sources"]], [str(self.old)])     # still offered
        # and the same copy works once the fault is gone
        self.assertEqual(self.copy()["result"]["state"], "switched")
        self.assertEqual(tree_digest(self.new), self.before)

    def test_an_unfinished_copy_that_cannot_be_removed_is_marked_and_never_used(self):
        with self.stopping_copy(after=3), mock.patch.object(install, "_remove_tree",
                                                            side_effect=PermissionError(13, "Access is denied")):
            job = self.copy(expect="failed")
        left = self.partial_folders()
        self.assertEqual(len(left), 1)
        self.assertTrue(left[0].name.startswith("CognacData.partial-"), left[0].name)
        note = (left[0] / install.PARTIAL_NOTE).read_text(encoding="utf-8")
        self.assertIn("unfinished copy", note)
        self.assertIn(str(self.old), note)
        self.assertIn(str(left[0]), job["error"])
        self.assertIn("could not be removed", job["error"])
        self.assertFalse(self.new.exists(), "a folder named CognacData is never half a copy")
        self.assertEqual(tree_digest(self.old), self.before)
        self.assertEqual(self.setting(), str(self.old))
        self.assertEqual(self.view()["last"]["partial"], str(left[0]))
        # the marked folder is no data folder to anyone: not found, not offered as a place
        found = install.detect(roots=[str(self.e), str(self.f)], environ={}, current=self.ctx.settings(),
                               local=str(self.local))
        self.assertNotIn(str(left[0]), [row["path"] for row in found["data_dir"]])
        self.assertNotIn(str(left[0]), [place["path"] for place in self.view()["sources"][0]["targets"]])
        with self.assertRaises(ValueError):
            install._remove_tree(str(self.old))             # only ever an unfinished copy is deleted

    def test_a_cancelled_copy_leaves_everything_as_it_was(self):
        reached, go_on = threading.Event(), threading.Event()
        real = install._copy_file

        def slow(source, target):
            real(source, target)
            reached.set()
            go_on.wait(30)

        with mock.patch.object(install, "_copy_file", side_effect=slow):
            job_id = self.start_copy()
            self.assertTrue(reached.wait(30))
            # while it runs: no second copy, no move, no other folder, and no start of the game
            self.assertTrue(any("being copied to CognacData" in text for text in install.launch_problems(self.ctx)))
            for action, body in (("migrate-data", {"confirm": True, "source": "x", "target": "y"}),
                                 ("migrate-choose", {"confirm": True, "use": "new"}),
                                 ("migrate-rollback", {"confirm": True}), ("move-data", {"confirm": True})):
                with self.assertRaises(ApiError) as caught:
                    self.post(action, body)
                self.assertEqual(caught.exception.status, 409, action)
            self.assertEqual(self.view()["job"], job_id)
            self.assertEqual(self.view()["last"]["state"], "copying")
            self.ctx.jobs.cancel(job_id)
            go_on.set()
            job = self.ctx.jobs.wait(job_id, 60)
        self.assertEqual(job["state"], "cancelled", job)
        self.assertFalse(self.new.exists())
        self.assert_nothing_changed()
        view = self.view()
        self.assertEqual((view["last"]["state"], view["last"]["partial"], view["job"]), ("cancelled", None, None))
        self.assertEqual(install.launch_problems(self.ctx), [])

    def test_a_conflict_keeps_both_copies_and_switches_nothing(self):
        fill_data_folder(self.new, save=b"another save, longer")
        (self.new / "cache-2" / "pipelines" / "pso.bin").unlink()
        (self.new / "only-new.txt").write_text("new", encoding="utf-8")
        (self.old / "only-old.txt").write_text("old!", encoding="utf-8")
        self.before = tree_digest(self.old)
        new_before = tree_digest(self.new)
        launcher_json = (self.settings / "launcher.json").read_bytes()
        with mock.patch.object(install, "_copy_file", side_effect=AssertionError("a conflict copies nothing")):
            job = self.copy()
        result = job["result"]
        self.assertEqual((result["state"], result["switched"]), ("conflict", False))
        conflict = result["conflict"]
        self.assertEqual((conflict["source"]["path"], conflict["source"]["files"]), (str(self.old), 6))
        self.assertEqual((conflict["target"]["path"], conflict["target"]["files"]), (str(self.new), 5))
        self.assertEqual(conflict["source"]["bytes"], sum(v[0] for v in self.before.values() if v))
        self.assertEqual(conflict["target"]["bytes"], sum(v[0] for v in new_before.values() if v))
        rows = {row["name"]: row for row in conflict["entries"]}
        self.assertEqual(sorted(rows), ["cache-2", "data", "notes.txt", "only-new.txt", "only-old.txt"])
        self.assertEqual((rows["cache-2"]["source"]["files"], rows["cache-2"]["target"]["files"], rows["cache-2"]["same"]),
                         (2, 1, False))
        self.assertEqual(rows["data"]["same"], False)                   # the same names, another size of a save
        self.assertEqual(rows["notes.txt"]["same"], True)
        self.assertEqual((rows["only-old.txt"]["target"], rows["only-new.txt"]["source"]), (None, None))
        self.assertEqual((conflict["both"], conflict["only_source"], conflict["only_target"], conflict["same"]),
                         (3, 1, 1, False))
        # both copies are kept as they were: nothing merged, nothing overwritten, nothing switched
        self.assertEqual(tree_digest(self.new), new_before)
        self.assertEqual((self.settings / "launcher.json").read_bytes(), launcher_json)
        self.assert_nothing_changed()
        view = self.view()
        self.assertEqual((view["last"]["state"], view["last"]["conflict"]["both"]), ("conflict", 3))
        self.assertFalse(view["rollback"]["available"])
        self.assertEqual(json.loads(common.to_json(install.overview(self.ctx)))["migration"]["last"]["conflict"],
                         conflict, "the page gets the conflict as the job found it")
        # the choice is the user's, and it is asked for: nothing happens without it
        with self.assertRaises(ApiError) as caught:
            self.post("migrate-choose", {"use": "new"})
        self.assertEqual(caught.exception.status, 400)
        with self.assertRaises(ApiError):
            self.post("migrate-choose", {"confirm": True, "use": "both"})
        self.assertEqual(self.setting(), str(self.old))
        # "the older folder": it stays in use, and both folders are still as they were
        answer = self.post("migrate-choose", {"confirm": True, "use": "old"})
        self.assertEqual(answer["data"]["path"], str(self.old))
        self.assertEqual(answer["migration"]["last"]["state"], "kept")
        self.assertEqual(tree_digest(self.new), new_before)
        self.assert_nothing_changed()
        with self.assertRaises(ApiError) as caught:                      # the conflict is decided: nothing to choose
            self.post("migrate-choose", {"confirm": True, "use": "new"})
        self.assertEqual(caught.exception.status, 409)

    def test_after_a_conflict_the_cognacdata_copy_is_used_only_when_chosen_and_can_be_left_again(self):
        fill_data_folder(self.new, save=b"the newer save")
        new_before = tree_digest(self.new)
        self.assertEqual(self.copy()["result"]["state"], "conflict")
        self.assertEqual(self.ctx.data_root(), str(self.old))
        answer = self.post("migrate-choose", {"confirm": True, "use": "new"})
        self.assertEqual(answer["data"]["path"], str(self.new))
        self.assertEqual(self.context().data_root(), str(self.new))
        last = answer["migration"]["last"]
        self.assertEqual((last["state"], last["how"], last["chosen"], last["in_use"]), ("switched", "chosen", "new", True))
        self.assertEqual(answer["migration"]["rollback"], {"available": True, "to": str(self.old), "why": None})
        # nothing was copied or merged either way
        self.assertEqual(tree_digest(self.new), new_before)
        self.assert_nothing_changed(setting=str(self.new))
        back = self.post("migrate-rollback", {"confirm": True})
        self.assertEqual(back["data"]["path"], str(self.old))
        self.assertEqual(tree_digest(self.new), new_before)
        self.assert_nothing_changed()

    def test_rollback_switches_back_and_keeps_the_new_copy(self):
        self.copy()
        self.assertEqual(self.ctx.data_root(), str(self.new))
        (self.new / "data" / "7952987A" / "save-02.dat").write_bytes(b"played after the copy")
        new_now = tree_digest(self.new)
        with self.assertRaises(ApiError) as caught:
            self.post("migrate-rollback", {})
        self.assertEqual(caught.exception.status, 400)
        self.assertEqual(self.ctx.data_root(), str(self.new))
        back = self.post("migrate-rollback", {"confirm": True})
        self.assertEqual(back["data"]["path"], str(self.old))
        self.assertEqual(self.setting(), str(self.old))                 # the setting as it was before the copy
        self.assertEqual(self.context().data_root(), str(self.old))
        self.assertEqual(tree_digest(self.new), new_now, "the new copy is kept, not deleted")
        self.assertEqual(tree_digest(self.old), self.before)
        last = back["migration"]["last"]
        self.assertEqual((last["state"], last["in_use_before"], last["now"]), ("rolled-back", str(self.old), str(self.new)))
        self.assertFalse(back["migration"]["rollback"]["available"])
        with self.assertRaises(ApiError) as caught:                      # there is nothing more to undo
            self.post("migrate-rollback", {"confirm": True})
        self.assertEqual(caught.exception.status, 409)
        # the older folder is offered again; the copy that was kept is then a conflict, never overwritten
        self.assertEqual([row["path"] for row in self.view()["sources"]], [str(self.old)])
        self.assertEqual(self.copy()["result"]["state"], "conflict")
        self.assertEqual(tree_digest(self.new), new_now)
        self.assert_nothing_changed()

    def test_rollback_is_refused_when_the_old_folder_is_gone(self):
        self.copy()
        aside = self.e / "moved-by-hand"
        self.old.rename(aside)
        info = self.view()["rollback"]
        self.assertEqual((info["available"], info["to"]), (False, str(self.old)))
        self.assertIn("no longer there", info["why"])
        with self.assertRaises(ApiError) as caught:
            self.post("migrate-rollback", {"confirm": True})
        self.assertEqual(caught.exception.status, 409)
        self.assertEqual(self.ctx.data_root(), str(self.new))
        aside.rename(self.old)

    def test_the_old_default_goes_to_the_default_of_a_new_install_and_back(self):
        old_default = self.local / "Leonida" / "d3d12"
        fill_data_folder(old_default, save=b"a save in the old default")
        self.old = old_default
        self.before = tree_digest(old_default)
        self.ctx.update_settings(data_dir="")                           # the core's fallback is in use
        self.assertEqual(self.ctx.data_root(), str(old_default))
        sources = self.view()["sources"]
        self.assertEqual([(row["path"], row["in_use"]) for row in sources],
                         [(str(old_default), True), (str(self.e / "LeonidaData"), False)])
        self.assertEqual(sources[0]["targets"][0]["path"], str(self.local / "CognacData"))
        result = self.copy()["result"]
        self.assertEqual((result["state"], result["to"]), ("switched", str(self.local / "CognacData")))
        self.assertEqual(self.setting(), str(self.local / "CognacData"))
        self.assertEqual(tree_digest(self.local / "CognacData"), self.before)
        self.post("migrate-rollback", {"confirm": True})
        self.assert_nothing_changed(setting="")                         # no setting again: exactly as it was
        self.assertEqual(self.ctx.data_root(), str(old_default))
        # the user went back to the old default: no start takes this for a new install, whatever is on the disk
        self.assertIsNone(install.adopt_default(self.ctx, [], str(self.tmp / "nothing-here")))
        self.assertEqual(self.setting(), "")

    def test_an_older_folder_that_is_found_but_not_in_use(self):
        in_use = self.f / "CognacData"
        self.ctx.update_settings(data_dir=str(in_use))
        view = self.view()
        self.assertEqual(view["kind"], "cognac")
        self.assertEqual([(row["path"], row["in_use"]) for row in view["sources"]], [(str(self.old), False)])
        self.assertEqual([place["path"] for place in view["sources"][0]["targets"]],
                         [str(self.new), str(self.local / "CognacData"), str(in_use)])
        # into the suggested place: the launcher then uses the copy, and the way back is the folder used before
        result = self.copy()["result"]
        self.assertEqual((result["state"], result["switched"], result["to"]), ("switched", True, str(self.new)))
        self.assert_nothing_changed(setting=str(self.new))
        view = self.view()
        self.assertEqual(view["sources"], [], "a folder that was dealt with is not offered again")
        self.assertEqual(view["rollback"], {"available": True, "to": str(in_use), "why": None})
        self.post("migrate-rollback", {"confirm": True})
        self.assertEqual(self.setting(), str(in_use))
        self.assertEqual(tree_digest(self.new), self.before)

    def test_a_copy_into_the_empty_folder_in_use_switches_nothing(self):
        in_use = self.f / "CognacData"
        in_use.mkdir()
        self.ctx.update_settings(data_dir=str(in_use))
        result = self.copy(target=in_use)["result"]
        self.assertEqual((result["state"], result["switched"]), ("copied", False))
        self.assertEqual(tree_digest(in_use), self.before)
        self.assert_nothing_changed(setting=str(in_use))
        view = self.view()
        self.assertEqual((view["last"]["state"], view["rollback"]["available"]), ("copied", False))

    def test_an_older_folder_with_nothing_in_it_is_only_switched(self):
        shutil.rmtree(self.old)
        view = self.view()
        self.assertEqual([(row["exists"], row["has_data"]) for row in view["sources"]], [(False, False)])
        result = self.copy()["result"]
        self.assertEqual((result["state"], result["files"], result["bytes"]), ("switched", 0, 0))
        self.assertTrue(self.new.is_dir())
        self.assertEqual(list(self.new.iterdir()), [])
        self.assertFalse(self.old.exists(), "the old folder is not made by a copy of it")
        self.post("migrate-rollback", {"confirm": True})
        self.assertEqual(self.setting(), str(self.old))

    def test_refusals(self):
        for action in ("migrate-data", "migrate-choose", "migrate-rollback"):
            for body in ({}, {"confirm": "yes"}, {"confirm": 1}):
                with self.assertRaises(ApiError) as caught:
                    self.post(action, body)
                self.assertEqual(caught.exception.status, 400, (action, body))
        source = self.view()["sources"][0]
        place = source["targets"][0]
        # a path never comes from the page: only the ids of the module's own lists are taken (a path is no id:
        # it is refused as too long, or as an id nobody has)
        for body, statuses in (({"source": str(self.old), "target": place["id"]}, (400, 404)),
                               ({"source": source["id"], "target": str(self.new)}, (400, 404)),
                               ({"source": r"E:\LeonidaData", "target": place["id"]}, (404,)),
                               ({"source": source["id"], "target": r"E:\CognacData"}, (404,)),
                               ({"source": source["id"], "target": "nosuch"}, (404,)),
                               ({"source": source["id"]}, (400,)), ({"target": place["id"]}, (400,)),
                               ({"source": 5, "target": place["id"]}, (400,))):
            with self.assertRaises(ApiError) as caught:
                self.post("migrate-data", dict(body, confirm=True))
            self.assertIn(caught.exception.status, statuses, body)
        # nothing while the game runs
        with mock.patch.object(self.ctx, "game_running", return_value=True):
            for action, body in (("migrate-data", {"confirm": True, "source": source["id"], "target": place["id"]}),
                                 ("migrate-choose", {"confirm": True, "use": "new"}),
                                 ("migrate-rollback", {"confirm": True})):
                with self.assertRaises(ApiError) as caught:
                    self.post(action, body)
                self.assertEqual(caught.exception.status, 409, action)
                self.assertIn("The game is running", caught.exception.message)
        # nothing to choose between and nothing to undo before a copy was made
        for action, body in (("migrate-choose", {"confirm": True, "use": "new"}), ("migrate-rollback", {"confirm": True})):
            with self.assertRaises(ApiError) as caught:
                self.post(action, body)
            self.assertEqual(caught.exception.status, 409, action)
        self.assertEqual(self.ctx.jobs.list(), [])
        self.assertFalse(self.new.exists())
        self.assert_nothing_changed()

    def test_folders_a_copy_cannot_be_made_between(self):
        inner = self.old / "CognacData"
        blocker = self.tmp / "a-file"
        blocker.write_text("x", encoding="utf-8")
        for target, words in ((self.old, "same folder"), (inner, "inside the old one"), (self.e, "inside the new one"),
                              (blocker, "is a file")):
            with self.assertRaises(ApiError) as caught:
                install.migrate_data(self.ctx, str(self.old), str(target), lambda *a: None)
            self.assertIn(words, caught.exception.message)
            self.assertIn("Nothing was copied", caught.exception.message)
        self.assertEqual(self.view()["last"]["state"], "failed")
        self.assertFalse(inner.exists())
        self.assert_nothing_changed()

    def test_no_room_on_the_drive_is_said_before_anything_is_copied(self):
        with mock.patch.object(common, "disk_usage", return_value={"path": str(self.e), "total_mb": 4096,
                                                                   "free_mb": 512, "used_mb": 3584}):
            job = self.copy(expect="failed")
        self.assertIn("0.5 GB free", job["error"])
        self.assertIn("Nothing was copied", job["error"])
        self.assertFalse(self.new.exists())
        self.assert_nothing_changed()

    @unittest.skipUnless(os.name == "nt", "directory junctions are a Windows thing")
    def test_a_link_in_the_data_folder_is_not_followed_and_the_copy_is_refused(self):
        elsewhere = self.tmp / "elsewhere"
        elsewhere.mkdir()
        (elsewhere / "big.bin").write_bytes(b"not part of the data folder")
        link = self.old / "cache-2" / "linked"
        made = subprocess.run(["cmd", "/c", "mklink", "/J", str(link), str(elsewhere)], capture_output=True,
                              check=False, creationflags=common.NO_WINDOW)
        if made.returncode != 0 or not os.path.isjunction(link):
            self.skipTest("a junction could not be made here")
        self.addCleanup(lambda: os.path.isjunction(link) and os.rmdir(link))
        job = self.copy(expect="failed")
        self.assertIn("links to other places", job["error"])
        self.assertIn(os.path.join("cache-2", "linked"), job["error"])
        self.assertIn("Nothing was copied", job["error"])
        self.assertFalse(self.new.exists())
        self.assertEqual((elsewhere / "big.bin").read_bytes(), b"not part of the data folder")
        self.assertEqual(self.setting(), str(self.old))
        self.assertEqual(self.partial_folders(), [])

    def test_a_copy_the_launcher_did_not_live_to_end_is_said_and_nothing_is_switched(self):
        partial = self.e / "CognacData.partial-20261215-120000"
        partial.mkdir()
        record = {"at": 1_800_000_000, "from": str(self.old), "to": str(self.new), "state": "copying", "stage": "copy",
                  "partial": str(partial), "setting_before": str(self.old), "in_use_before": str(self.old)}
        self.ctx.write_json(install.MIGRATION_STORE, {"version": 1, "last": record})
        view = self.view()
        self.assertEqual((view["last"]["state"], view["last"]["whole"], view["last"]["partial"]),
                         ("interrupted", False, str(partial)))
        self.assertFalse(view["rollback"]["available"])
        self.assertEqual(self.ctx.data_root(), str(self.old))
        # verified and renamed, but the launcher ended before the switch: still the old folder, and no way "back"
        fill_data_folder(self.new)
        self.ctx.write_json(install.MIGRATION_STORE, {"version": 1, "last": dict(record, state="verified",
                                                                             partial=None, now=str(self.new))})
        view = self.view()
        self.assertEqual((view["last"]["state"], view["last"]["whole"], view["last"]["in_use"]),
                         ("interrupted", True, False))
        self.assertFalse(view["rollback"]["available"])
        # the switch itself was made and only its note was not: it reads as made, and can be undone
        self.ctx.update_settings(data_dir=str(self.new))
        view = self.view()
        self.assertEqual((view["last"]["state"], view["rollback"]["available"]), ("switched", True))
        # a file that is not this module's reads as nothing done
        self.ctx.write_json(install.MIGRATION_STORE, {"last": "yesterday", "history": 5, "done": [1]})
        self.assertIsNone(self.view()["last"])

    def test_the_search_feeds_the_offer_and_use_points_at_a_cognacdata_place(self):
        self.ctx.update_settings(data_dir=str(self.f / "CognacData"))
        with mock.patch.object(install, "detect", return_value={"game_dir": [], "data_dir": [
                {"path": str(self.tmp / "G" / "LeonidaData"), "source": "x", "exists": True, "cache": False,
                 "saves": False, "kind": "older"},
                {"path": str(self.new), "source": "x", "exists": False, "cache": False, "saves": False,
                 "kind": "cognac"}]}):
            self.post("detect", {})
        (self.tmp / "G" / "LeonidaData").mkdir(parents=True)
        self.assertEqual([row["path"] for row in self.view()["sources"]], [str(self.tmp / "G" / "LeonidaData")])
        answer = self.post("use", {"what": "data_dir", "index": 1})
        self.assertEqual(answer["data"]["path"], str(self.new))


class CognacDataPreviewTests(CognacDataBase):
    can_run = False

    def test_in_preview_nothing_is_copied(self):
        source = self.view()["sources"][0]
        answer = self.post("migrate-data", {"confirm": True, "source": source["id"],
                                            "target": source["targets"][0]["id"]})
        self.assertEqual(answer, {"preview": True, "would_run": ["copy", str(self.old), str(self.new)]})
        self.assertEqual(self.ctx.jobs.list(), [])
        self.assertFalse(self.new.exists())
        self.assert_nothing_changed()
        with self.assertRaises(ApiError) as caught:                      # no dialog in preview
            self.post("migrate-data", {"confirm": True, "source": source["id"], "pick": True})
        self.assertEqual(caught.exception.status, 409)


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
        # Until 2026-12-15 an RTX 4070 or 5080 was given "rtx3060-next" and told it was "this project's RTX 3060
        # 12 GB reference": the RTX 3060 profiles are for that card only (backend/machine.py is_reference).
        cases = (("NVIDIA GeForce RTX 2080 Ti", 11264, "turing", "RTX 20", "balanced", False),
                 ("NVIDIA GeForce RTX 4070", 12288, "ada", "RTX 40", "balanced", True),
                 ("NVIDIA GeForce RTX 5080", 16384, "blackwell", "RTX 50", "balanced", True))
        for name, vram, arch, gen, profile, framegen in cases:
            with self.subTest(name=name):
                caps = hardware.summarize_capabilities(probe_answer(name, vram, arch=arch), FACTS)
                self.assertEqual(caps["gpu"]["generation"], gen)
                self.assertEqual(caps["gpu"]["dlss_frame_generation"], framegen)
                for play in (True, False):
                    explained = self.explain(probe_answer(name, vram, arch=arch), play=play)
                    self.assertEqual(explained["profile"], profile)
                    self.assertFalse(explained["measured"])
                    self.assertNotIn("3060", json.dumps(explained, ensure_ascii=False))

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
