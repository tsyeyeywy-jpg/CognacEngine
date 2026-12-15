#!/usr/bin/env python3
"""The way of a player of launcher 1.3.0 with runtime 1.3.1.5 (published as VictoriaEngine) to the Cognac Launcher,
from beginning to end, by hand, as README.md says it.

    python -I tests/test_cognac_from_130.py

The former installation is made up with the files the published packages really have: the folder VictoriaEngine,
runtime\\victoria-runtime.json, runtime\\bin\\VictoriaEngine.exe, runtime\\victoria-settings.json, its SHA256SUMS.txt, and
%APPDATA%\\Leonida\\victora\\runtimes.json as launcher 1.3.0 writes it. The executables are PE headers with words; nothing
is started, and the settings folder is a temporary one.

Covered: the new bundle unpacked beside the old folder, tools\\adopt_install.py, the first start: the new runtime is
chosen and can start, the saves, mods, cache, components and settings are there, the old folder is byte for byte what it
was, with the same times; the settings the new runtime does not take are named and keep their defaults; the player's
folders keep their names (VictoriaEngine in a path, a Windows user called Victoria); a first start before anything was
taken over; a launcher updated in place, where the old runtime stays and the new one goes beside it; a runtime the
player chose himself stays chosen while its drive is not connected.
"""
from __future__ import annotations

import contextlib
import hashlib
import importlib.util
import io
import json
import os
import shutil
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

REPO = Path(__file__).resolve().parents[1]
BACK = REPO / "launcher" / "cognac" / "backend"


def load(name: str, path: Path):
    module = sys.modules.get(name)
    if module is not None and os.path.normcase(getattr(module, "__file__", "") or "") == os.path.normcase(str(path)):
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = load("cognac_common", BACK / "common.py")
runtimes = load("cognac_runtimes", BACK / "runtimes.py")
updates = load("cognac_updates", BACK / "updates.py")
library = load("cognac_library", BACK / "library.py")
install = load("cognac_install", BACK / "install.py")
fixtures = load("cognac_fixtures", REPO / "launcher" / "cognac" / "tools" / "fixtures.py")
adopt = load("cognac_adopt_install", REPO / "tools" / "adopt_install.py")
core = common.load_core()
common.set_language("en")

SLOT = "data/7952987A/saves/user/config/SGTA50000~0011223344556677"
SHIPPED = {"profile": "city", "console": "series-s", "output": "1920x1080", "scale": "0.45", "mode": "borderless",
           "hdr": "0", "vsync": "0", "tearing": "1", "cap": "60", "pacing": "0", "upscaler": "dlss", "preset": "K",
           "sharp": "0.4", "fg": "off", "af": "16x", "controls": "auto", "prompts": "auto", "triggers": "1",
           "mods": "1", "intro": "0", "mips": "2048", "warm": "1"}
# Changed by the player; "preset" J and "sharp" 0.35 are values the new package's launch script stops at.
OWN = dict(SHIPPED, profile="clear", output="2560x1440", scale="0.667", cap="120", controls="mnk", preset="J", sharp="0.35")


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def former_package(root: Path, settings: dict = OWN) -> Path:
    """runtime\\ of VictoriaEngine-1.3.0-with-runtime-1.3.1.5-win64.zip after some weeks of play."""
    words = tuple(w.replace(b"COGNAC", b"LARP") for w in fixtures.WORDS) + (b"VictoriaEngine build",)
    fixtures.make_pe(str(root / "bin" / "VictoriaEngine.exe"), words=words, size=1024 * 1024 + 100)
    package = {
        "bin/launch.ps1": b"# launch 1.3.1.5", "bin/configure.ps1": b"# configure", "bin/SDL3.dll": b"sdl of 1.3.1.5",
        "victoria-runtime.json": b'{\n  "format": 1,\n  "runtime": "VictoriaEngine"\n}\n',
        "victoria-settings.json": (json.dumps(SHIPPED, indent=2) + "\n").encode(),
        "BUILD.txt": b"VictoriaEngine v1.3.1.5 - City\n", "README-FIRST.txt": b"VictoriaEngine City 1.3.1.5\n",
        "VictoriaEngine.bat": b"@echo off\n", "configure.cmd": b"@echo off\n", "series-s-city-clear.cmd": b"@echo off\n",
        "tools/presets/settings-city-v2.ini": b"[picture]\n", "tools/presets/settings-city-clear.ini": b"[picture]\n",
    }
    played = {
        f"{SLOT}/v12/0": b"a block of the save", f"{SLOT}/v12/manifest": b"\4\0\0\0SGTA\4\0\0\0Slot",
        "data/7952987A/title.ini": b"language = ru\n", "mods/my mod/mod.asi": b"mod", "user.env": b"LARP_HITCH_MS=250\n",
        "game-dir.txt": "D:\\Игры\\Game\n".encode(), "cache/shaders/ab/cdef": b"dxil",
        "cache/pipelines/drawn-pipelines.txt": b"a1\n", "cache/dstorage/data.bin": b"decoded", "cache/dstorage/index.bin": b"where",
        "bin/D3D12/D3D12Core.dll": b"agility", "bin/dlss/nvngx_dlss.dll": b"dlss", "logs/runtime.lock": b"",
    }
    for name, data in {**package, **played}.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    listed = dict(package, **{"bin/VictoriaEngine.exe": (root / "bin/VictoriaEngine.exe").read_bytes()})
    (root / "SHA256SUMS.txt").write_text("".join(f"{digest(data)}  {name}\n" for name, data in sorted(listed.items())),
                                         encoding="utf-8")
    if settings is not SHIPPED:
        (root / "victoria-settings.json").write_text(json.dumps(settings, indent=2) + "\n", encoding="utf-8")
    return root


def former_settings(config: Path, package: Path) -> None:
    """%APPDATA%\\Leonida of launcher 1.3.0: its runtimes.json with the bundled runtime chosen."""
    record = {"adapter": "victoria-package", "path": str(package), "exe": str(package / "bin" / "VictoriaEngine.exe"),
              "prefix": "LARP", "family": "victoria-engine", "roles": ["CACHE_DIR", "DATA_DIR"], "problems": [], "notes": [],
              "limits": [], "version": None, "build": "RTX 3060", "status": "supported", "label": "VictoriaEngine",
              "kind": "VictoriaEngine", "checks": runtimes.CHECKS, "language": f"en/{runtimes.CHECKS}",
              "identity": {"starter": "bin\\launch.ps1"}, "id": "bbfe131571ba", "source": "bundled", "added": 1.0}
    folder = config / "victora"
    folder.mkdir(parents=True)
    (folder / "runtimes.json").write_text(json.dumps(
        {"format": 1, "active": "bbfe131571ba", "runtimes": {"bbfe131571ba": record}}, indent=2), encoding="utf-8")


def contents(root: Path) -> dict:
    """{name: (bytes, time)} of every file: the old installation is only read."""
    return {p.relative_to(root).as_posix(): (p.read_bytes(), p.stat().st_mtime_ns) for p in root.rglob("*") if p.is_file()}


class From130Base(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="cognac 1.3.0 Игры ")
        self.base = Path(self._tmp.name).resolve()
        self.old = self.base / "VictoriaEngine-1.3.0-with-runtime-1.3.1.5-win64" / "VictoriaEngine"
        self.package = former_package(self.old / "runtime")
        (self.old / "VictoriaEngine.exe").write_bytes(b"MZ the starter of 1.3.0")
        self.config = self.base / "Roaming" / "Leonida"
        former_settings(self.config, self.package)
        self.game = fixtures.fake_game(str(self.base / "Game"))
        self.before = contents(self.old)

    def tearDown(self):
        updates._state.pop("manifest", None)
        self._tmp.cleanup()

    def new_launcher(self, runtime: bool = True, where: str = "Cognac-1.5.0") -> Path:
        """The new archive unpacked into a folder of its own, with its runtime or with runtime\\README.txt alone."""
        app = self.base / where
        if runtime:
            declared = runtimes.features.read_features(fixtures.PACKAGE)["features"]
            fixtures.fake_package(str(app / "runtime"), features=declared)
        else:
            (app / "runtime").mkdir(parents=True)
            (app / "runtime" / "README.txt").write_text("A runtime may be put here.\n", encoding="utf-8")
        return app

    def first_start(self, app: Path) -> common.Context:
        self.assertTrue(common.adopt_former_settings(str(self.config)))
        ctx = common.Context(repo=str(app), settings_dir=str(self.config / "cognac"), can_run=True, core=core)
        ctx.update_settings(game_dir=self.game)
        ctx.modules.update(runtimes=runtimes)
        runtimes.start(ctx)
        return ctx

    def take_over(self, app: Path, *extra: str) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
            code = adopt.main(["--from", str(self.old / "runtime"), "--to", str(app / "runtime"), *extra])
        return code, out.getvalue()


class From130(From130Base):
    def test_by_hand_from_beginning_to_end(self):
        app = self.new_launcher()
        new = app / "runtime"
        code, said = self.take_over(app)
        self.assertEqual(code, 0, said)
        # The saves, mods, own switches, components and the cache are there.
        for name in (f"{SLOT}/v12/0", f"{SLOT}/v12/manifest", "data/7952987A/title.ini", "mods/my mod/mod.asi", "user.env",
                     "game-dir.txt", "cache/shaders/ab/cdef", "cache/pipelines/drawn-pipelines.txt", "bin/D3D12/D3D12Core.dll",
                     "bin/dlss/nvngx_dlss.dll"):
            self.assertEqual((new / name).read_bytes(), self.before["runtime/" + name][0], name)
        self.assertFalse((new / adopt.STAGED).exists())
        for name in ("cache/dstorage/data.bin", "cache/dstorage/index.bin"):       # the decoded textures: real copies
            self.assertEqual((new / name).read_bytes(), self.before["runtime/" + name][0], name)
            self.assertFalse(os.path.samefile(new / name, self.old / "runtime" / name), name)
        # The settings: what the new launch script takes; the rest keeps the new default and is named.
        settings = json.loads((new / "cognac-settings.json").read_text(encoding="utf-8"))
        shipped = json.loads((new / "cognac-settings.json.shipped").read_text(encoding="utf-8"))
        self.assertEqual({k: settings[k] for k in ("profile", "output", "scale", "cap", "controls")},
                         {"profile": "clear", "output": "2560x1440", "scale": "0.667", "cap": "120", "controls": "mnk"})
        self.assertEqual((settings["preset"], settings["sharp"]), (shipped["preset"], shipped["sharp"]))
        self.assertIn("preset=J", said)
        self.assertIn("sharp=0.35", said)
        # The first start: the new runtime is chosen, nothing stands in the way of a start, its saves are listed.
        ctx = self.first_start(app)
        active = runtimes.active(ctx)
        self.assertEqual((active["path"], active["status"]), (str(new), "supported"))
        self.assertEqual(runtimes._ve_file(str(new))["refused"], {})
        plan = runtimes.launch_plan(ctx)
        self.assertEqual((plan["adapter"], plan["cwd"]), ("cognac-package", str(new)))
        self.assertEqual(Path(library._save_paths(ctx)[2]), new / "data" / "7952987A" / "saves")
        # The old runtime is still listed under its real folder, with why it does not start.
        former = [r for r in runtimes.listing(ctx)["runtimes"] if r["path"] == str(self.package)]
        self.assertEqual([r["status"] for r in former], ["unsupported"])
        self.assertEqual(contents(self.old), self.before)

    def test_a_first_start_before_anything_is_taken_over(self):
        ctx = self.first_start(self.new_launcher())
        self.assertEqual(runtimes.active(ctx)["path"], str(self.base / "Cognac-1.5.0" / "runtime"))
        self.assertEqual(runtimes.launch_plan(ctx)["adapter"], "cognac-package")
        self.assertEqual(contents(self.old), self.before)

    def test_settings_never_changed_take_the_new_defaults(self):
        (self.package / "victoria-settings.json").write_bytes((json.dumps(SHIPPED, indent=2) + "\n").encode())
        app = self.new_launcher()
        default = (app / "runtime" / "cognac-settings.json").read_bytes()
        code, said = self.take_over(app)
        self.assertEqual(code, 0, said)
        self.assertEqual((app / "runtime" / "cognac-settings.json").read_bytes(), default)
        self.assertIn("never changed", said)

    def test_settings_that_do_not_read_are_named_and_stop_nothing(self):
        (self.package / "victoria-settings.json").write_bytes(b"\0" * 200)
        app = self.new_launcher()
        code, said = self.take_over(app)
        self.assertEqual(code, 0, said)
        self.assertIn("victoria-settings.json (cannot be read", said)
        self.assertTrue((app / "runtime" / SLOT / "v12" / "0").is_file())

    def test_the_players_folders_keep_their_names(self):
        app = self.new_launcher()
        user = self.base / "Users" / "Victoria" / "VictoriaEngine" / "runtime"
        user.mkdir(parents=True)
        text = json.dumps({"adapter": "victoria-package", "path": str(user), "exe": str(user / "bin" / "VictoriaEngine.exe"),
                           "gone": str(self.base / "no such" / "victoria-engine")}).encode()
        out = json.loads(common.rename_former(text))
        self.assertEqual((out["adapter"], out["path"]), ("cognac-package", str(user)))
        ctx = self.first_start(app)
        self.assertIn(str(self.package), [r["path"] for r in runtimes.listing(ctx)["runtimes"]])

    def test_a_launcher_updated_in_place_gets_the_new_runtime_beside_the_old_one(self):
        archive = self.base / "runtime.zip"
        helpers = load("cognac_updates_tests", REPO / "tests" / "test_cognac_updates.py")
        helpers.runtime_zip(archive, helpers.runtime_files("1.5.0.0"))
        ctx = self.first_start(self.old)
        manifest = {"tag": "v1.5.0", "channel": "stable", "released": "2026-12-16T00:00:00Z", "changes": {}, "notes_url": None,
                    "caches": None, "launcher": None,
                    "runtime": {"version": "1.5.0.0", "min_launcher": "1.4.0", "known_builds": {}, "exe_sha256": "0" * 64,
                                "asset": {"name": "r.zip", "size": archive.stat().st_size, "sha256": "0" * 64, "url": "x"}}}
        updates._state["manifest"] = manifest
        shown = updates.status(ctx)["runtime"]
        self.assertEqual((shown["kind"], shown["can_install"], shown["install_target"]),
                         ("foreign", True, str(self.old / "runtime-cognac")))
        ctx.require_no_game = lambda what: None
        install = updates.install_runtime
        with mock.patch.object(updates, "download", lambda url, path, *a, **k: path.write_bytes(archive.read_bytes())), \
                mock.patch.object(updates, "install_runtime", lambda *a, **k: install(*a, check_exe=lambda r, v: None, **k)):
            updates._work(ctx, "install-runtime", True, manifest, lambda *a: None)
        self.assertTrue((self.old / "runtime-cognac" / "bin" / "Cognac.exe").is_file())
        after = {name: value for name, value in contents(self.old).items() if not name.startswith("runtime-cognac/")}
        self.assertEqual(after, self.before)

    def test_a_chosen_runtime_stays_chosen_while_its_drive_is_not_connected(self):
        app = self.new_launcher()
        ctx = common.Context(repo=str(app), settings_dir=str(self.base / "settings"), can_run=True, core=core)
        ctx.modules.update(runtimes=runtimes)
        absent = next(f"{letter}:\\My runtime" for letter in "QWXYZBA" if not os.path.isdir(f"{letter}:\\"))
        record = runtimes.inspect({"adapter": "cognac-package", "path": absent})
        runtimes._save(ctx, {"format": 1, "active": record["id"], "runtimes": {record["id"]: dict(record, source="manual")}})
        runtimes.start(ctx)
        self.assertEqual(runtimes.active(ctx)["path"], absent)
        # The same runtime with its folder deleted on a drive that is there gives way to the launcher's own.
        record = runtimes.inspect({"adapter": "cognac-package", "path": str(self.base / "deleted" / "runtime")})
        runtimes._save(ctx, {"format": 1, "active": record["id"], "runtimes": {record["id"]: dict(record, source="manual")}})
        runtimes.start(ctx)
        self.assertEqual(runtimes.active(ctx)["path"], str(app / "runtime"))


class TheCard(From130Base):
    """The same by the launcher itself: one card at the first start (backend/install.py, web/js/updates.js)."""

    def launcher(self, app: Path, former: bool = True) -> common.Context:
        ctx = self.first_start(app) if former else common.Context(
            repo=str(app), settings_dir=str(self.config / "cognac"), can_run=True, core=core)
        if not former:
            ctx.modules.update(runtimes=runtimes)
            runtimes.start(ctx)
        ctx.modules["install"] = install
        ctx.game_running = lambda: False
        self.routes = install.routes(ctx)
        return ctx

    def offer(self) -> dict:
        return self.routes[("GET", "/api/install/former")]({})

    def take(self, source) -> str:
        return self.routes[("POST", "/api/install/former/take")]({"confirm": True, "source": str(source)})["job"]

    def test_it_is_offered_and_taken_over(self):
        app = self.new_launcher()
        ctx = self.launcher(app)
        self.assertEqual(self.offer(), {"found": str(self.package), "target": str(app / "runtime"), "job": None})
        for body in ({"source": str(self.package)}, {"confirm": True, "source": str(self.base / "Game")}):
            with self.assertRaises(common.ApiError):
                self.routes[("POST", "/api/install/former/take")](body)
        ended = ctx.jobs.wait(self.take(self.package), 60)
        self.assertEqual(ended["state"], "done", ended)
        self.assertEqual(sorted(ended["result"]["settings"]), ["preset=J", "sharp=0.35"])
        for name in (f"{SLOT}/v12/0", f"{SLOT}/v12/manifest", "mods/my mod/mod.asi", "cache/shaders/ab/cdef",
                     "cache/dstorage/index.bin"):
            self.assertEqual((app / "runtime" / name).read_bytes(), self.before["runtime/" + name][0], name)
        self.assertEqual(json.loads((app / "runtime/cognac-settings.json").read_text(encoding="utf-8"))["profile"], "clear")
        self.assertEqual(contents(self.old), self.before)
        self.assertIsNone(self.offer()["found"], "the new runtime has saves now")
        self.assertTrue(any("preset=J" in line for line in ctx.log_tail()["lines"]))

    def test_it_is_found_beside_the_launcher_without_its_settings(self):
        shutil.rmtree(self.config)                          # a new Windows, a cleaned %APPDATA%
        app = self.new_launcher(where="Cognac-1.5.0-with-runtime/Cognac")
        self.launcher(app, former=False)
        self.assertEqual(self.offer()["found"], str(self.package))

    def test_it_is_not_offered_again(self):
        app = self.new_launcher()
        ctx = self.launcher(app)
        answer = self.routes[("POST", "/api/install/former/decline")]({"source": str(self.package)})
        self.assertIsNone(answer["found"])
        again = common.Context(repo=str(app), settings_dir=str(self.config / "cognac"), can_run=True, core=core)
        again.modules.update(ctx.modules)
        self.assertIsNone(install.former_offer(again)["found"])
        self.assertEqual(contents(self.old), self.before)

    def test_not_offered_to_a_runtime_that_was_played_or_without_saves_to_take(self):
        app = self.new_launcher()
        self.launcher(app)
        (app / "runtime/data").mkdir()
        self.assertEqual(self.offer()["found"], str(self.package), "an empty folder is no save")
        (app / "runtime/data/title.ini").write_bytes(b"language = en")
        self.assertIsNone(self.offer()["found"])
        (app / "runtime/data/title.ini").unlink()
        shutil.rmtree(self.package / "data")
        self.assertIsNone(self.offer()["found"])

    def test_cancelled_or_failed_it_is_offered_again_and_then_ends_whole(self):
        app = self.new_launcher()
        ctx = self.launcher(app)
        adopt_used = install._adopt()
        real = adopt_used.take_over

        def cancelled(plan, source, say, progress):
            def stop(*args):
                raise common.JobCancelled()
            return real(plan, source, say=say, progress=stop)

        def failing(plan, source, say, progress):
            plan.steps.append(("copy", source / "data/gone.bin", app / "runtime" / adopt_used.STAGED / "gone.bin"))
            return real(plan, source, say=say, progress=progress)

        for broken, state in ((cancelled, "cancelled"), (failing, "failed")):
            with mock.patch.object(adopt_used, "take_over", broken):
                ended = ctx.jobs.wait(self.take(self.package), 60)
            self.assertEqual(ended["state"], state, ended)
            self.assertFalse((app / "runtime/data").exists(), "no half set of saves under its name")
            self.assertEqual(self.offer()["found"], str(self.package))
        ended = ctx.jobs.wait(self.take(self.package), 60)
        self.assertEqual(ended["state"], "done", ended)
        self.assertEqual((app / "runtime" / SLOT / "v12/0").read_bytes(), b"a block of the save")
        self.assertEqual(contents(self.old), self.before)

    def test_no_game_and_no_update_meanwhile(self):
        app = self.new_launcher()
        ctx = self.launcher(app)
        go, inside = threading.Event(), threading.Event()
        adopt_used = install._adopt()

        def slow(plan, source, say, progress):
            inside.set()
            go.wait(30)
            return {"made": 0, "problems": []}

        with mock.patch.object(adopt_used, "take_over", slow):
            job = self.take(self.package)
            self.assertTrue(inside.wait(30))
            self.assertEqual(self.offer()["job"], job)
            self.assertTrue(any("taken over from VictoriaEngine" in text for text in install.launch_problems(ctx)))
            ctx.isolated, ctx.update_pending = False, False
            with mock.patch.dict(updates._state, {"manifest": {"runtime": None, "launcher": None}}), \
                    self.assertRaises(common.ApiError) as caught:
                updates.apply(ctx, {"what": "runtime"})
            self.assertIn("VictoriaEngine", caught.exception.message)
            go.set()
            self.assertEqual(ctx.jobs.wait(job, 60)["state"], "done")

    def test_the_old_game_running_is_said(self):
        app = self.new_launcher()
        ctx = self.launcher(app)
        with mock.patch.object(install._adopt(), "game_runs", lambda root: True):
            ended = ctx.jobs.wait(self.take(self.package), 60)
        self.assertEqual(ended["state"], "failed")
        self.assertIn("is running", ended["error"])


if __name__ == "__main__":
    unittest.main(verbosity=1)
