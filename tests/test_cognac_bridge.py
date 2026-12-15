#!/usr/bin/env python3
"""The bridge from launcher 1.3.0 (its former name VictoriaEngine) to the Cognac Launcher.

    python -I tests/test_cognac_bridge.py

Launcher 1.3.0 offers an update only when the latest release carries VictoriaEngine-<version>-win64-portable.zip under
the address of a repository named VictoriaEngine, and installs it with its own updater. tools/build_release.py --bridge
writes that archive from the finished Cognac package. GitHub gives the addresses of a renamed repository with its new
name: a release of tsyeyeywy-jpg/CognacEngine is refused whatever it carries, so no bridge is part of our releases and
the users of 1.3.0 move by hand (README.md, tests/test_cognac_from_130.py). These tests run the code of 1.3.0 itself:
tests/fixtures/launcher-1.3.0 holds update_worker.py and components.py byte for byte as commit a83ad2c published them.

Everything happens in the temp folder with small made-up files: nothing is downloaded, no launcher is started.
"""
from __future__ import annotations

import ast
import hashlib
import importlib.util
import re
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
FORMER = REPO / "tests" / "fixtures" / "launcher-1.3.0"


def load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


build = load("cognac_build_release", REPO / "tools" / "build_release.py")
former_worker = load("victoria_update_worker_130", FORMER / "update_worker.py")
new_worker = load("cognac_update_worker_now", REPO / "launcher" / "cognac" / "backend" / "update_worker.py")


def former_release_rule():
    """release(data) of launcher 1.3.0's components.py with its own REPO, alone (the module itself needs the whole old
    launcher)."""
    body = ast.parse((FORMER / "components.py").read_text(encoding="utf-8")).body
    parts = [node for node in body if isinstance(node, ast.FunctionDef) and node.name == "release"
             or isinstance(node, ast.Assign) and getattr(node.targets[0], "id", None) == "REPO"]

    class Common:
        VERSION = "1.3.0"

    names = {"re": re, "common": Common, "Error": ValueError}
    exec(compile(ast.Module(parts, []), "components.py", "exec"), names)
    return names["release"]


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


class Bridge(unittest.TestCase):
    VERSION = "1.5.0"

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="cognac-bridge-")
        self.base = Path(self._tmp.name).resolve()
        self.package = self.base / "Cognac"
        files = {
            "CognacLauncher.exe": b"MZ the native window", "CognacLauncher.bat": b"@echo off\r\n",
            "python/python.exe": b"MZ python", "python/Lib/os.py": b"# os",
            "launcher/cognac/server.py": b"# server", "launcher/cognac/pipe.py": b"# pipe",
            "launcher/cognac/backend/common.py": f'VERSION = "{self.VERSION}"\n'.encode(),
            "launcher/cognac/backend/update_worker.py": b"# worker",
            "docs/cognac_install.md": b"# docs", "viewer/serve.py": b"# viewer", "tools/leonida_launcher.py": b"# core",
            "LICENSE": b"GPL", "README.md": b"# Cognac", "THIRD-PARTY-NOTICES.md": b"# notices",
            "runtime/README.txt": b"a runtime may be put here", "SHA256SUMS.txt": b"of the Cognac package",
        }
        for name, data in files.items():
            path = self.package / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        self.archive = Path(build.write_bridge(str(self.package), str(self.base), self.VERSION))

    def tearDown(self):
        self._tmp.cleanup()

    def old_installation(self) -> Path:
        """A portable launcher 1.3.0 with a runtime and files of the user's."""
        root = self.base / "Старый лаунчер"
        for name, data in {
            "VictoriaEngine.exe": b"MZ the starter of 1.3.0", "VictoraLauncher.bat": b"old bat",
            "python/python.exe": b"MZ python", "launcher/victora/server.py": b"# old server",
            "launcher/victora/backend/common.py": b'VERSION = "1.3.0"\n', "launcher/victora/web/index.html": b"old page",
            "runtime/bin/VictoriaEngine.exe": b"MZ the runtime", "runtime/data/save.bin": b"a save",
            "mods/mine.asi": b"a mod", "LICENSE": b"GPL", "README.md": b"# VictoriaEngine",
        }.items():
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        return root.resolve()

    def published(self, repository: str, bridge: bool = True) -> dict:
        """The release as GitHub's API describes it for a repository of that name, with or without the bridge."""
        tag = f"v{self.VERSION}"
        where = f"https://github.com/{repository}/releases/download/{tag}/"
        names = [f"Cognac-{self.VERSION}-win64-portable.zip"] + ([self.archive.name] if bridge else [])
        return {"tag_name": tag, "assets": [
            {"name": name, "browser_download_url": where + name, "digest": "sha256:" + sha(self.archive),
             "size": self.archive.stat().st_size} for name in names]}

    def test_launcher_130_refuses_every_archive_of_the_renamed_repository(self):
        # Its request to .../repos/tsyeyeywy-jpg/VictoriaEngine/releases/latest is answered by way of GitHub's redirect,
        # with the addresses of CognacEngine; it compares them with its own name of the repository.
        rule = former_release_rule()
        for bridge in (True, False):
            with self.assertRaises(ValueError):
                rule(self.published("tsyeyeywy-jpg/CognacEngine", bridge))

    def test_launcher_130_offers_it_from_a_repository_of_the_former_name_only(self):
        rule = former_release_rule()
        offered = rule(self.published("tsyeyeywy-jpg/VictoriaEngine"))
        self.assertTrue(offered["available"])
        self.assertEqual((offered["latest"], offered["sha"]), (self.VERSION, sha(self.archive)))
        with self.assertRaises(ValueError):                         # without the bridge it finds nothing to install
            rule(self.published("tsyeyeywy-jpg/VictoriaEngine", bridge=False))

    def test_the_updater_of_130_installs_it_and_keeps_the_users_files(self):
        root = self.old_installation()
        stage, backup = root / ".ve-upgrade-test", root / "previous-launcher-test"
        stage.mkdir()
        backup.mkdir()
        files = former_worker.unpack(self.archive, stage, sha(self.archive), self.VERSION)
        former_worker.apply(root, stage, files, backup)
        self.assertEqual((root / "VictoriaEngine.exe").read_bytes(), b"MZ the native window")
        self.assertEqual((root / "launcher/cognac/pipe.py").read_bytes(), b"# pipe")
        self.assertEqual((root / "README.md").read_bytes(), b"# Cognac")
        self.assertEqual((root / "VictoraLauncher.bat").read_bytes(), b"@echo off\r\n")
        self.assertEqual((root / "runtime/bin/VictoriaEngine.exe").read_bytes(), b"MZ the runtime")
        self.assertEqual((root / "runtime/data/save.bin").read_bytes(), b"a save")
        self.assertEqual((root / "mods/mine.asi").read_bytes(), b"a mod")
        self.assertFalse((root / "runtime/README.txt").exists())    # nothing below runtime\\ is ever installed
        self.assertEqual((backup / "VictoriaEngine.exe").read_bytes(), b"MZ the starter of 1.3.0")

    def test_a_damaged_archive_is_refused_by_130(self):
        root = self.old_installation()
        stage = root / "stage"
        stage.mkdir()
        with self.assertRaises(ValueError):
            former_worker.unpack(self.archive, stage, "0" * 64, self.VERSION)
        with self.assertRaises(ValueError):
            former_worker.unpack(self.archive, stage, sha(self.archive), "1.5.1")

    def test_the_old_entry_runs_the_new_server(self):
        root = self.old_installation()
        stage = root / "stage"
        stage.mkdir()
        files = former_worker.unpack(self.archive, stage, sha(self.archive), self.VERSION)
        former_worker.apply(root, stage, files, root / "backup")
        (root / "launcher/cognac/server.py").write_text("import sys\nRAN = (__name__, sys.argv[0])\n", encoding="utf-8")
        argv = list(sys.argv)
        try:
            names: dict = {"__name__": "__main__", "__file__": str(root / "launcher/victora/server.py")}
            seen = {}
            import runpy
            original = runpy.run_path
            runpy.run_path = lambda path, run_name=None: seen.update(path=path, run_name=run_name)
            try:
                exec(compile((root / "launcher/victora/server.py").read_text(encoding="utf-8"), "server.py", "exec"), names)
            finally:
                runpy.run_path = original
        finally:
            sys.argv[:] = argv
        self.assertEqual(Path(seen["path"]), root / "launcher" / "cognac" / "server.py")
        self.assertEqual(seen["run_name"], "__main__")

    def test_the_next_update_comes_from_the_cognac_archive_and_drops_the_old_names(self):
        root = self.old_installation()
        stage = root / ".ve-upgrade-test"
        stage.mkdir()
        files = former_worker.unpack(self.archive, stage, sha(self.archive), self.VERSION)
        former_worker.apply(root, stage, files, root / "previous-launcher-test")
        # The program puts its copy under its own name at its first start (KeepOwnName in CognacLauncher.cpp).
        (root / "CognacLauncher.exe").write_bytes((root / "VictoriaEngine.exe").read_bytes())
        self.assertEqual(new_worker.program(root), root / "CognacLauncher.exe")
        former = new_worker.listed_files(root)
        self.assertIn("VictoriaEngine.exe", former)
        done: list = []
        new_files = {name for name in former if not name.startswith(("VictoriaEngine", "VictoraLauncher", "launcher/victora/"))}
        new_worker.retire(root, former, new_files | {"CognacLauncher.exe"}, root / "backup/launcher-1.5.0", done)
        for gone in ("VictoriaEngine.exe", "VictoraLauncher.bat", "launcher/victora/server.py"):
            self.assertFalse((root / gone).exists(), gone)
        self.assertTrue((root / "CognacLauncher.exe").exists())
        self.assertTrue((root / "runtime/bin/VictoriaEngine.exe").exists())     # the user's runtime is not the launcher's

    def test_the_release_tool_checks_the_bridge(self):
        sys.path.insert(0, str(REPO / "tools"))
        try:
            release = load("cognac_make_release", REPO / "tools" / "make_release.py")
        finally:
            sys.path.pop(0)
        self.assertEqual(release.bridge_identity(self.archive), self.VERSION)
        self.assertEqual(release.audit(self.archive, "VictoriaEngine/"), [])
        with zipfile.ZipFile(self.archive, "a") as z:
            z.writestr("VictoriaEngine/launcher/extra.py", b"not in the list")
        with self.assertRaises(SystemExit):
            release.bridge_identity(self.archive)
        with self.assertRaises(SystemExit):
            release.bridge_identity(self.package / "CognacLauncher.exe")

    def test_only_a_three_number_version_makes_a_bridge(self):
        with self.assertRaises(SystemExit):
            build.write_bridge(str(self.package), str(self.base), "1.5.0-rc.1")


if __name__ == "__main__":
    unittest.main(verbosity=1)
