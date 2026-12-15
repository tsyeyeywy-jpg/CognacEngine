#!/usr/bin/env python3
"""tools/adopt_install.py: a new runtime folder set up from an existing installation, which is only read.

    python -I tests/test_cognac_adopt.py

Two small made-up installations in the temp folder. Checked: saves, mods, user files and components are copied; shaders
and blobs are hard links (the same file, no space) while the appended lists are copies, so a list written in one
installation never shows in the other; the decoded storage cache is left out; nothing the new folder has is replaced
except its plain defaults, which stay beside it; the existing installation is byte for byte what it was; a running
game, the same folder twice and a folder without a runtime are refused. Saves are all or nothing: two sets are never
mixed (the runtime opens the highest version of a save and deletes the others), and a run cut short leaves none of them
under their name. The way from a runtime of the former name is in test_cognac_from_130.py.
"""
from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import os
import sys
import tempfile
import unittest
import unittest.mock
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("cognac_adopt", REPO / "tools" / "adopt_install.py")
adopt = importlib.util.module_from_spec(spec)
sys.modules["cognac_adopt"] = adopt
spec.loader.exec_module(adopt)

BLOBS = "cache/pipelines/blobs-windows-v1-aa-bb-plain"
OLD = {
    "bin/Cognac.exe": b"MZ old", "cognac-runtime.json": b"{}", "bin/dlss/nvngx_dlss.dll": b"dlss",
    "bin/D3D12/D3D12Core.dll": b"agility", "bin/SDL3.dll": b"sdl of the old one", "bin/launch.ps1": b"old script",
    "user.env": b"COGNAC_X=1", "game-dir.txt": b"D:\\Game", "controls.ini": b"mine",
    "cognac-settings.json": b'{"profile": "metro"}', "data/7952987A/save.bin": b"a save", "mods/a/mod.asi": b"mod",
    "cache/shaders/ab/cdef": b"dxil", "cache/shaders/ab/.tmp-1-2": b"half", "cache/images/larp-image-1.dll": b"image",
    f"{BLOBS}/ab/cdef": b"blob", f"{BLOBS}/warm-manifest-v1.bin": b"manifest",
    "cache/pipelines/drawn-pipelines.txt": b"a1\n", "cache/pipelines/created-pipelines.bin": b"VICPSOS1",
    "cache/dstorage/data.bin": b"larp dstorage: decoded", "cache/dstorage/index.bin": b"larp dstorage: index",
    "logs/play.log": b"log", "backup/x.exe": b"backup",
}
NEW = {"bin/Cognac.exe": b"MZ new", "cognac-runtime.json": b"{}", "bin/SDL3.dll": b"sdl of the new one",
       "bin/launch.ps1": b"new script", "cognac-settings.json": b'{"profile": "city"}'}


def lay(root: Path, files: dict) -> Path:
    for name, data in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    return root


def contents(root: Path) -> dict:
    return {p.relative_to(root).as_posix(): p.read_bytes() for p in root.rglob("*") if p.is_file()}


class Adopt(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="cognac-adopt-")
        base = Path(self._tmp.name).resolve()
        self.old = lay(base / "Старая установка", OLD)
        self.new = lay(base / "new" / "runtime", NEW)
        self.before = contents(self.old)

    def tearDown(self):
        self._tmp.cleanup()

    def run_tool(self, *extra: str) -> tuple[int, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = adopt.main(["--from", str(self.old), "--to", str(self.new), *extra])
        return code, out.getvalue() + err.getvalue()

    def test_everything_arrives_and_the_old_installation_is_untouched(self):
        report = self.new.parent / "report.json"
        code, text = self.run_tool("--report", str(report))
        self.assertEqual(code, 0, text)
        got = contents(self.new)
        for name in ("data/7952987A/save.bin", "mods/a/mod.asi", "user.env", "game-dir.txt", "controls.ini",
                     "cognac-settings.json", "bin/dlss/nvngx_dlss.dll", "cache/shaders/ab/cdef",
                     f"{BLOBS}/ab/cdef", "cache/pipelines/drawn-pipelines.txt"):
            self.assertEqual(got[name], OLD[name], name)
        self.assertEqual(got["bin/Cognac.exe"], b"MZ new")
        self.assertEqual(got["bin/launch.ps1"], b"new script")
        self.assertEqual(got["bin/SDL3.dll"], b"sdl of the new one")            # what the package ships stays
        self.assertEqual(got["cognac-settings.json.shipped"], b'{"profile": "city"}')
        for name in got:
            self.assertFalse(name.startswith(("logs/", "backup/")) or ".tmp-" in name, name)
        self.assertEqual(contents(self.old), self.before)
        self.assertEqual(json.loads(report.read_text(encoding="utf-8"))["problems"], [])

    def test_written_once_files_are_links_and_lists_are_copies(self):
        self.assertEqual(self.run_tool()[0], 0)
        for name in ("cache/shaders/ab/cdef", f"{BLOBS}/ab/cdef", "cache/images/larp-image-1.dll"):
            self.assertTrue(os.path.samefile(self.old / name, self.new / name), name)
        for name in ("cache/pipelines/drawn-pipelines.txt", "cache/pipelines/created-pipelines.bin",
                     "data/7952987A/save.bin"):
            self.assertFalse(os.path.samefile(self.old / name, self.new / name), name)
        with open(self.new / "cache/pipelines/drawn-pipelines.txt", "ab") as f:
            f.write(b"b2\n")
        # The runtime replaces an entry by renaming a new file over it: the other installation keeps the old one.
        fresh = self.new / "cache/shaders/ab/new"
        fresh.write_bytes(b"again")
        os.replace(fresh, self.new / "cache/shaders/ab/cdef")
        (self.new / BLOBS / "ab/cdef").unlink()
        self.assertEqual(contents(self.old), self.before)

    def test_a_dry_run_and_the_switches(self):
        before = contents(self.new)
        code, text = self.run_tool("--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("to link: 4 files", text)        # the shader, the image, the blob and the manifest beside it
        self.assertEqual(contents(self.new), before)
        self.assertEqual(self.run_tool("--no-cache", "--no-saves", "--no-mods", "--no-components")[0], 0)
        got = contents(self.new)
        self.assertFalse([name for name in got if name.startswith(("cache/", "data/", "mods/", "bin/dlss"))])
        self.assertEqual(got["user.env"], b"COGNAC_X=1")

    def test_a_second_run_changes_nothing(self):
        self.assertEqual(self.run_tool()[0], 0)
        (self.new / "data/7952987A/save.bin").write_bytes(b"played on")
        after = contents(self.new)
        self.assertEqual(self.run_tool()[0], 0)
        self.assertEqual(contents(self.new), after)

    def test_two_sets_of_saves_are_never_mixed(self):
        # As the runtime keeps them: a new version of a save beside the old one, then the old one deleted.
        slot = "data/7952987A/saves/u/c/SGTA50000~0011223344556677"
        (self.old / "data/7952987A/save.bin").unlink()
        lay(self.old, {f"{slot}/v5/0": b"old, chapter 5", f"{slot}/v5/manifest": b"m5"})
        self.assertEqual(self.run_tool()[0], 0)
        self.assertEqual((self.new / slot / "v5" / "0").read_bytes(), b"old, chapter 5")
        for root, version, words in ((self.old, "v12", b"old, chapter 6"), (self.new, "v9", b"NEW, chapter 20")):
            for path in (root / slot / "v5").iterdir():
                path.unlink()
            (root / slot / "v5").rmdir()
            lay(root, {f"{slot}/{version}/0": words, f"{slot}/{version}/manifest": b"m"})
        code, text = self.run_tool()
        self.assertEqual(code, 0, text)
        self.assertEqual([p.name for p in (self.new / slot).iterdir()], ["v9"])
        self.assertIn("never mixed", text)

    def store(self, root: Path) -> dict:
        return {name: data for name, data in contents(root).items() if name.startswith("cache/dstorage")}

    def test_the_decoded_textures_are_copied_never_linked(self):
        code, text = self.run_tool()
        self.assertEqual(code, 0, text)
        self.assertEqual(self.store(self.new), self.store(self.old))
        self.assertEqual(len(self.store(self.new)), 2)
        for name in adopt.STORE:        # the runtime writes into both in place
            self.assertFalse(os.path.samefile(self.old / "cache/dstorage" / name, self.new / "cache/dstorage" / name))
        with open(self.new / "cache/dstorage/data.bin", "r+b") as f:
            f.write(b"emptied")
        self.assertEqual(contents(self.old), self.before)

    def test_a_store_of_the_new_folder_stays(self):
        lay(self.new, {"cache/dstorage/data.bin": b"its own", "cache/dstorage/index.bin": b"its own index"})
        self.assertEqual(self.run_tool()[0], 0)
        self.assertEqual(self.store(self.new), {"cache/dstorage/data.bin": b"its own",
                                                "cache/dstorage/index.bin": b"its own index"})
        # A data.bin alone is what a run cut short leaves: no store to the runtime, taken anew.
        (self.new / "cache/dstorage/index.bin").unlink()
        self.assertEqual(self.run_tool()[0], 0)
        self.assertEqual(self.store(self.new), self.store(self.old))

    def test_the_index_comes_last(self):
        real = os.replace

        def replace(a, b):
            if Path(b).name == "index.bin":
                self.assertEqual((self.new / "cache/dstorage/data.bin").read_bytes(), OLD["cache/dstorage/data.bin"])
                raise OSError(5, "power cut")
            return real(a, b)

        with unittest.mock.patch.object(adopt.os, "replace", replace):
            code, text = self.run_tool()
        self.assertEqual(code, 1)
        self.assertEqual(list(self.store(self.new)), ["cache/dstorage/data.bin"])
        self.assertEqual((self.new / "data/7952987A/save.bin").read_bytes(), b"a save", "the saves do not wait for it")

    def test_a_store_that_changes_while_it_is_copied_is_left_out(self):
        source, target = adopt.check(self.old, self.new)
        plan, grown = adopt.make_plan(source, target), []

        def play():                     # the old game was started: it appends to both files
            if not grown:
                grown.append(True)
                for name in adopt.STORE:
                    with open(self.old / "cache/dstorage" / name, "ab") as f:
                        f.write(b" and more")

        problem = adopt.copy_store(*plan.stores[0], tick=play)
        self.assertIn("changed while it was copied", problem)
        self.assertEqual(self.store(self.new), {})

    def test_a_game_started_meanwhile_keeps_the_saves_from_being_used(self):
        with unittest.mock.patch.object(adopt, "game_runs", side_effect=(False, True)):
            code, text = self.run_tool()
        self.assertEqual(code, 1)
        self.assertIn("its game was started while this ran", text)
        self.assertFalse((self.new / "data").exists())
        self.assertEqual(self.run_tool()[0], 0)
        self.assertEqual((self.new / "data/7952987A/save.bin").read_bytes(), b"a save")

    def test_a_drive_with_little_room_gets_the_rest_without_the_store(self):
        disk = adopt.shutil.disk_usage(self.new)._replace(free=5 << 30)
        with unittest.mock.patch.object(adopt.shutil, "disk_usage", lambda path: disk):
            code, text = self.run_tool()
        self.assertEqual(code, 0, text)
        self.assertIn("decoded textures", text)
        self.assertEqual(self.store(self.new), {})
        self.assertEqual((self.new / "data/7952987A/save.bin").read_bytes(), b"a save")

    def test_settings_changed_in_the_new_folder_stay(self):
        self.assertEqual(self.run_tool()[0], 0)
        (self.new / "cognac-settings.json").write_bytes(b'{"profile": "mine by now"}')
        self.assertEqual(self.run_tool()[0], 0)
        self.assertEqual((self.new / "cognac-settings.json").read_bytes(), b'{"profile": "mine by now"}')
        self.assertEqual((self.new / "cognac-settings.json.shipped").read_bytes(), NEW["cognac-settings.json"])

    def test_a_run_cut_short_leaves_no_saves_and_no_half_file(self):
        lay(self.old, {f"data/7952987A/saves/{n}": b"save %d" % n for n in range(40)})
        source, target = adopt.check(self.old, self.new)

        def cut(done, total, text):
            raise KeyboardInterrupt

        with self.assertRaises(KeyboardInterrupt):
            adopt.carry_out(adopt.make_plan(source, target), workers=2, say=lambda *_: None, progress=cut)
        self.assertFalse((self.new / "data").exists(), "saves only under the folder's working name")
        (self.new / adopt.STAGED / "7952987A/saves/7").parent.mkdir(parents=True, exist_ok=True)
        (self.new / adopt.STAGED / "7952987A/saves/7").write_bytes(b"sa")           # what a power cut leaves
        self.assertEqual(self.run_tool()[0], 0)
        self.assertEqual({p.name: p.read_bytes() for p in (self.new / "data/7952987A/saves").iterdir()},
                         {str(n): b"save %d" % n for n in range(40)})
        self.assertFalse((self.new / adopt.STAGED).exists())
        self.assertFalse([p for p in self.new.rglob("*") if p.name.endswith(".adopt-part")])

    def test_saves_that_could_not_all_be_copied_do_not_take_their_name(self):
        real = adopt.shutil.copy2

        def copy2(source, target, **kw):
            if Path(source).name == "save.bin":
                raise OSError(5, "a bad sector")
            return real(source, target, **kw)

        with unittest.mock.patch.object(adopt.shutil, "copy2", copy2):
            code, text = self.run_tool()
        self.assertEqual(code, 1)
        self.assertFalse((self.new / "data").exists())
        self.assertIn("a bad sector", text)
        self.assertEqual(contents(self.old), self.before)

    def test_the_launchers_folders_may_be_named(self):
        home = self.old.parent / "Cognac 1.5.0"
        home.mkdir()
        self.old = self.old.rename(home / "runtime").parent
        before, self.new = contents(self.old), self.new.parent
        code, text = self.run_tool()
        self.assertEqual(code, 0, text)
        self.assertEqual((self.new / "runtime/data/7952987A/save.bin").read_bytes(), b"a save")
        self.assertEqual(contents(self.old), before)

    def test_what_is_refused(self):
        code, text = self.run_tool("--to", str(self.old))
        self.assertEqual(code, 2, text)
        code, text = self.run_tool("--to", str(self.old / "inside"))
        self.assertEqual(code, 2, text)
        (self.new / "bin/Cognac.exe").unlink()
        self.assertEqual(self.run_tool()[0], 2)

    @unittest.skipUnless(sys.platform == "win32", "file locks of Windows")
    def test_a_running_game_is_refused(self):
        import ctypes
        lock = self.old / "logs" / "runtime.lock"
        lock.write_bytes(b"")
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.CreateFileW.restype = ctypes.c_void_p
        handle = kernel.CreateFileW(str(lock), 0xC0000000, 0, None, 3, 0, None)      # opened for itself alone
        try:
            code, text = self.run_tool()
        finally:
            kernel.CloseHandle(ctypes.c_void_p(handle))
        self.assertEqual(code, 2)
        self.assertIn("running", text)


if __name__ == "__main__":
    unittest.main(verbosity=1)
