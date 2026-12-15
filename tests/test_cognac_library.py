#!/usr/bin/env python3
"""The COGNAC launcher's mods and saves backend (launcher/cognac/backend/library.py) on fake trees.

    python -I tests/test_cognac_library.py

Every test runs in a settings folder of its own in the temp folder (common.Context(settings_dir=..., can_run=False)):
its launcher.json points the data and mods folders inside it, so the user's saves and mods are never listed, moved
or deleted, nothing is started and no window or dialog opens (the one test of the file dialog replaces it). Mod trees
are built the way tests/test_leonida_mods.py builds them, save trees the way tests/test_leonida_saves.py does: made-up
bytes, nothing from a real save or from the game.

Covered: the mod list (kinds, scripts, manifests that do not read, in Russian), swap and camera conflicts, the switch
writing mod.json and nothing else, the mod check (missing, empty, unsafe and oversized scripts), the guides served by
name only, the save list (plain, packed and broken containers), backup of one and of all, restore (confirmation, the
backup before it, names only from the list), duplicate (name rules), delete (moved, never erased), export and import
through the dialog, the bytes viewer, refusal of every change while a game runs (the runner, or the run's status file
naming a live process), one change at a time, and that nothing outside the temp tree is touched.
"""
from __future__ import annotations

import contextlib
import hashlib
import importlib.util
import io
import json
import os
import re
import struct
import sys
import tempfile
import time
import types
import unittest
from unittest import mock
import zipfile

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BACKEND = os.path.join(REPO, "launcher", "cognac", "backend")


def _load(name: str, path: str):
    module = sys.modules.get(name)
    if module is not None and os.path.normcase(getattr(module, "__file__", "") or "") == os.path.normcase(path):
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = _load("cognac_common", os.path.join(BACKEND, "common.py"))
library = _load("cognac_library", os.path.join(BACKEND, "library.py"))
ApiError = common.ApiError


def _fingerprint(paths: list[str]) -> dict:
    """Size, time and SHA-256 of each file that exists: to show that a test left it alone."""
    out = {}
    for path in paths:
        try:
            with open(path, "rb") as f:
                out[path] = (os.path.getmtime(path), hashlib.sha256(f.read()).hexdigest())
        except OSError:
            out[path] = None
    return out


# The user's own files this suite must never change: the shared launcher.json and the repository's example mods.
_CORE = common.load_core()
_WATCHED = [_CORE.config_path()] + [os.path.join(REPO, "mods", name, "mod.json")
                                    for name in sorted(os.listdir(os.path.join(REPO, "mods")))
                                    if os.path.isfile(os.path.join(REPO, "mods", name, "mod.json"))]
_BEFORE = _fingerprint(_WATCHED)


def _read(path: str) -> bytes:
    with open(path, "rb") as f:
        return f.read()


def write_mod(mods: str, folder: str, manifest, files: dict | None = None) -> str:
    path = os.path.join(mods, folder)
    os.makedirs(path, exist_ok=True)
    text = manifest if isinstance(manifest, str) else json.dumps(manifest, indent=2)
    with open(os.path.join(path, "mod.json"), "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    for name, data in (files or {}).items():
        full = os.path.join(path, *name.split("/"))
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "wb") as f:
            f.write(data)
    return path


def asav(kind: int, mode: int, body: bytes) -> bytes:
    """An ASAV-shaped blob as tests/test_leonida_saves.py makes one (made-up header, made-up body)."""
    head = bytearray(0x170)
    head[0:4] = b"ASAV"
    struct.pack_into("<7I", head, 4, 2, kind, mode, 0, 0x170, 0, 0x170 + len(body))
    struct.pack_into("<Q", head, 0x20, 1700000000)
    head[0x28:0x28 + 10] = "Hello".encode("utf-16-le")
    head[0x128:0x12C] = b"slot"
    return bytes(head) + body


PLAIN = asav(2, 1, b'{"a":1}\r\n' * 40)
PACKED = asav(1, 3, bytes((i * 167 + i // 7) % 256 for i in range(8192)))


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="cognac-library-")
        self.addCleanup(self.tmp.cleanup)
        self.ctx = common.Context(settings_dir=self.tmp.name, can_run=False)
        self.routes = library.routes(self.ctx)
        self.mods = self.ctx.mods_dir()
        self.data = self.ctx.data_root()

    def call(self, method: str, action: str, body: dict | None = None):
        return self.routes[(method, "/api/library/" + action)](body or {})

    def refused(self, method: str, action: str, body: dict | None, status: int) -> ApiError:
        with self.assertRaises(ApiError) as caught:
            self.call(method, action, body)
        self.assertEqual(caught.exception.status, status, caught.exception.message)
        return caught.exception

    def tree(self) -> dict:
        """Every file under the temp folder with its bytes' hash (to show that a refused request changed nothing)."""
        out = {}
        for base, _dirs, files in os.walk(self.tmp.name):
            for name in files:
                full = os.path.join(base, name)
                with open(full, "rb") as f:
                    out[os.path.relpath(full, self.tmp.name)] = hashlib.sha256(f.read()).hexdigest()
        return out


# ---------------------------------------------------------------- mods

class ModsTests(Base):
    def test_the_list_reads_every_kind_of_mod(self):
        write_mod(self.mods, "a_lua", {"name": "Lua mod", "enabled": True, "script": "main.lua",
                                       "description": "Рисует FPS.", "author": "Тест", "version": "1.2"},
                  {"main.lua": b"leonida.log('hi')\n"})
        write_mod(self.mods, "b_swap", {"name": "Swap", "enabled": False, "game_version": "1.0.2.1",
                                        "archetype_swaps": [{"from": "player_story000_00", "to": "cs_mandy"}]})
        write_mod(self.mods, "c_camera", {"camera": {"view_mode": "first_person", "contexts": [0]}})
        write_mod(self.mods, "d_broken", '{"name": "Broken",')
        os.makedirs(os.path.join(self.mods, "e_no_manifest"))
        data = self.call("GET", "mods/list")
        by = {m["folder"]: m for m in data["mods"]}
        self.assertEqual(sorted(by), ["a_lua", "b_swap", "c_camera"])
        self.assertEqual(by["a_lua"]["kinds"], ["lua"])
        self.assertEqual((by["a_lua"]["description"], by["a_lua"]["author"], by["a_lua"]["version"]),
                         ("Рисует FPS.", "Тест", "1.2"))
        self.assertEqual(by["a_lua"]["script"]["size"], 18)
        self.assertIsNone(by["a_lua"]["script"]["problem"])
        self.assertEqual(by["a_lua"]["warnings"], [])      # a Lua mod is not "a mod that changes nothing"
        self.assertEqual((by["b_swap"]["swap_count"], by["b_swap"]["swaps"][0]["from_hash"]), (1, "0xE472B687"))
        self.assertEqual(by["b_swap"]["game_version"], "1.0.2.1")
        self.assertEqual(by["c_camera"]["camera"]["view_mode"], "first_person")
        self.assertEqual(len(data["errors"]), 1)
        self.assertEqual(data["errors"][0]["folder"], "d_broken")
        self.assertIn("not JSON", data["errors"][0]["text"])
        self.assertEqual(data["counts"], {"total": 3, "enabled": 2, "broken": 1, "lua": 1, "lua_enabled": 1,
                                          "swaps_active": 0, "conflicts": 0})
        self.assertEqual(data["folder"], os.path.abspath(self.mods))
        self.assertFalse(data["runtime_reads_this"])    # a temp folder is not where leonida.exe looks
        self.assertTrue(data["passed_as_env"])          # so a start passes it (more_text)

    def test_a_mods_folder_the_runtime_would_not_find_is_passed_to_the_start(self):
        # No folder yet: nothing to pass (the page says the folder is missing).
        self.assertFalse(os.path.isdir(self.mods))
        self.assertEqual(library.more_text(self.ctx), [])
        os.makedirs(self.mods)
        self.assertEqual(library.more_text(self.ctx), [f"LEONIDA_MODS={os.path.abspath(self.mods)}"])
        # The folder leonida.exe finds by itself is not passed.
        original = library.runtime_mods_folder
        library.runtime_mods_folder = lambda _ctx: os.path.abspath(self.mods)
        try:
            self.assertEqual(library.more_text(self.ctx), [])
            self.assertFalse(self.call("GET", "mods/list")["passed_as_env"])
        finally:
            library.runtime_mods_folder = original
        # A ";" would split -MoreText's pairs: such a folder is not passed.
        odd = os.path.join(self.tmp.name, "a;b")
        os.makedirs(odd)
        self.ctx.update_settings(mods_dir=odd)
        self.assertEqual(library.more_text(self.ctx), [])

    def test_two_enabled_mods_swapping_one_model_are_a_pair(self):
        swap = lambda to: [{"from": "player_story000_00", "to": to}]   # noqa: E731
        write_mod(self.mods, "a_first", {"name": "First", "archetype_swaps": swap("cs_mandy")})
        write_mod(self.mods, "b_second", {"name": "Second", "archetype_swaps": swap("cs_lucia")})
        write_mod(self.mods, "c_off", {"name": "Off", "enabled": False, "archetype_swaps": swap("cs_monalisa")})
        write_mod(self.mods, "d_other", {"name": "Other", "archetype_swaps": [{"from": "cs_mandy", "to": "cs_lucia"}]})
        data = self.call("GET", "mods/list")
        self.assertEqual(data["conflicts"], [{"model": "player_story000_00", "model_hash": "0xE472B687",
                                              "winner": "b_second", "winner_name": "Second",
                                              "overrides": "a_first", "overrides_name": "First"}])
        by = {m["folder"]: m for m in data["mods"]}
        self.assertTrue(by["a_first"]["conflict"] and by["a_first"]["overridden"])
        self.assertTrue(by["b_second"]["conflict"])
        self.assertFalse(by["c_off"]["conflict"])
        self.assertFalse(by["d_other"]["conflict"])
        self.assertEqual(by["b_second"]["swaps"][0]["overrides"], "a_first")
        # Switching one of the pair off ends the conflict.
        self.call("POST", "mods/enable", {"folder": "a_first", "enabled": False})
        self.assertEqual(self.call("GET", "mods/list")["conflicts"], [])

    def test_two_cameras_are_a_pair_too(self):
        write_mod(self.mods, "a_cam", {"camera": {"view_mode": "first_person"}})
        write_mod(self.mods, "b_cam", {"camera": {"view_mode": "default"}})
        data = self.call("GET", "mods/list")
        self.assertEqual([(c["winner"], c["overrides"]) for c in data["camera_conflicts"]], [("b_cam", "a_cam")])
        self.assertEqual(data["counts"]["conflicts"], 1)

    def test_the_switch_writes_that_manifest_and_nothing_else(self):
        write_mod(self.mods, "one", {"name": "One", "enabled": True, "script": "main.lua"}, {"main.lua": b"x"})
        write_mod(self.mods, "two", {"name": "Two", "enabled": True, "script": "main.lua"}, {"main.lua": b"y"})
        other = _read(os.path.join(self.mods, "two", "mod.json"))
        answer = self.call("POST", "mods/enable", {"folder": "one", "enabled": False})
        self.assertFalse(answer["mod"]["enabled"])
        with open(os.path.join(self.mods, "one", "mod.json"), encoding="utf-8") as f:
            self.assertIs(json.load(f)["enabled"], False)
        self.assertEqual(_read(os.path.join(self.mods, "two", "mod.json")), other)
        self.assertTrue(self.call("POST", "mods/enable", {"folder": "one", "enabled": True})["mod"]["enabled"])
        for folder in ("nope", "../one", "one/..", "ONE", "", "C:\\one"):
            with self.assertRaises(ApiError, msg=folder) as caught:
                self.call("POST", "mods/enable", {"folder": folder, "enabled": False})
            self.assertIn(caught.exception.status, (400, 404))
        self.refused("POST", "mods/enable", {"folder": "one", "enabled": "maybe"}, 400)

    def test_a_manifest_that_does_not_read_is_not_switched(self):
        write_mod(self.mods, "bad", '{"enabled": "yes"}')
        self.refused("POST", "mods/enable", {"folder": "bad", "enabled": False}, 404)
        with open(os.path.join(self.mods, "bad", "mod.json"), encoding="utf-8") as f:
            self.assertEqual(f.read(), '{"enabled": "yes"}')

    def test_the_check_finds_missing_empty_unsafe_and_oversized_scripts(self):
        write_mod(self.mods, "good", {"script": "src/main.lua"}, {"src/main.lua": b"print(1)\n"})
        write_mod(self.mods, "missing", {"script": "main.lua"})
        write_mod(self.mods, "empty", {"script": "main.lua"}, {"main.lua": b""})
        write_mod(self.mods, "climbs", {"script": "../good/src/main.lua"})
        write_mod(self.mods, "not_lua", {"script": "main.txt"}, {"main.txt": b"x"})
        write_mod(self.mods, "device", {"script": "nul.lua"})
        write_mod(self.mods, "huge", {"script": "main.lua"}, {"main.lua": b"-" * (library.MAX_SCRIPT + 1)})
        write_mod(self.mods, "off_missing", {"enabled": False, "script": "main.lua"})
        check = self.call("GET", "mods/check")
        levels = {}
        for problem in check["problems"]:
            levels.setdefault(problem["folder"], set()).add(problem["level"])
        self.assertNotIn("good", levels)
        for folder in ("missing", "empty", "climbs", "not_lua", "device", "huge"):
            self.assertEqual(levels.get(folder), {"bad"}, folder)
        self.assertEqual(levels.get("off_missing"), {"warn"})     # a disabled mod is not loaded: a warning
        self.assertFalse(check["ok"])
        self.assertEqual(check["bad"], 6)
        self.assertEqual(check["checked"], 8)

    def test_a_clean_folder_checks_ok(self):
        write_mod(self.mods, "good", {"name": "Good", "script": "main.lua"}, {"main.lua": b"print(1)\n"})
        check = self.call("GET", "mods/check")
        self.assertEqual((check["ok"], check["problems"], check["checked"]), (True, [], 1))

    def test_no_mods_folder_is_an_empty_list(self):
        data = self.call("GET", "mods/list")
        self.assertEqual((data["mods"], data["errors"], data["exists"]), ([], [], False))
        self.assertEqual(self.call("GET", "mods/check")["checked"], 0)

    def test_the_guides_are_served_by_name_only(self):
        guide = self.call("GET", "mods/guide", {"doc": "lua"})
        self.assertTrue(guide["text"].startswith("# Lua mods"))
        self.assertEqual(guide["file"], "docs/lua-modding.md")
        self.assertTrue(self.call("GET", "mods/guide", {})["text"].startswith("# Lua mods"))
        self.assertTrue(self.call("GET", "mods/guide", {"doc": "format"})["text"].startswith("# Mods"))
        for doc in ("../README", "docs/launcher.md", "LUA", "C:\\Windows\\win.ini"):
            self.refused("GET", "mods/guide", {"doc": doc}, 400)

    def test_open_folder_only_says_what_it_would_open_in_preview(self):
        write_mod(self.mods, "one", {"script": "main.lua"}, {"main.lua": b"x"})
        self.assertEqual(self.call("POST", "mods/open"), {"preview": True, "would_open": os.path.abspath(self.mods)})
        self.assertEqual(self.call("POST", "mods/open", {"folder": "one"})["would_open"],
                         os.path.join(os.path.abspath(self.mods), "one"))
        self.refused("POST", "mods/open", {"folder": ".."}, 404)

    def test_the_tool_is_loaded_once(self):
        first = library.mods_tool(self.ctx)
        self.assertIs(first, library.mods_tool(self.ctx))
        self.assertIs(first, sys.modules["leonida_mods"])
        self.assertIs(library.saves_tool(self.ctx), sys.modules["leonida_saves"])


# ---------------------------------------------------------------- saves

class SavesBase(Base):
    def setUp(self):
        super().setUp()
        self.S = library.saves_tool(self.ctx)
        self.root = self.S.saves_root(self.data)
        self.backups = self.S.backups_dir(self.data)
        self.player = self.make("Player", [("Save Game Data", PLAIN), ("Save Game Header", b"h" * 296)])
        self.story = self.make("SARC0015", [("Save Game Data", PACKED), ("Save Game Header", b"h" * 296)])

    def make(self, name, blobs, version=1, user="0009000000000001", config="cfg"):
        vdir = os.path.join(self.root, user, config, self.S.container_dir_name(name), f"v{version}")
        os.makedirs(vdir)
        for i, (_n, data) in enumerate(blobs):
            with open(os.path.join(vdir, str(i)), "wb") as f:
                f.write(data)
        with open(os.path.join(vdir, "manifest"), "wb") as f:
            f.write(self.S.build_manifest(name, name, [n for n, _ in blobs]))
        return f"{user}/{config}/{self.S.container_dir_name(name)}"

    def wait(self, answer: dict) -> dict:
        job = self.ctx.jobs.wait(answer["job"], 20)
        self.assertEqual(job["state"], "done", job.get("error"))
        return job["result"]

    def by_name(self) -> dict:
        return {c["name"]: c for c in self.call("GET", "saves/list")["containers"]}


class SavesTests(SavesBase):
    def test_the_list_tells_plain_from_packed(self):
        data = self.call("GET", "saves/list")
        self.assertEqual(data["root"], self.root)
        self.assertFalse(data["game_running"])
        by = {c["name"]: c for c in data["containers"]}
        self.assertEqual(set(by), {"Player", "SARC0015"})
        self.assertEqual((by["Player"]["status"], by["SARC0015"]["status"]), ("plain", "packed"))
        self.assertEqual(by["Player"]["id"], self.player)
        self.assertEqual(by["Player"]["size"], len(PLAIN) + 296)
        self.assertEqual(by["Player"]["version"], 1)
        self.assertEqual([b["name"] for b in by["SARC0015"]["blobs"]], ["Save Game Data", "Save Game Header"])
        self.assertTrue(by["SARC0015"]["blobs"][0]["packed"])
        self.assertEqual(data["total_size"], sum(c["size"] for c in data["containers"]))

    def test_a_container_without_a_readable_version_is_broken(self):
        folder = os.path.join(self.root, "0009000000000001", "cfg", self.S.container_dir_name("Gone"), "v2")
        os.makedirs(folder)
        with open(os.path.join(folder, "manifest"), "wb") as f:
            f.write(b"\x09\x00\x00\x00x")
        gone = next(c for c in self.call("GET", "saves/list")["containers"] if c["folder"].startswith("Gone~"))
        self.assertEqual(gone["status"], "broken")
        self.assertIn("manifest", gone["note"])

    def test_backup_of_one_and_of_all(self):
        one = self.wait(self.call("POST", "saves/backup", {"id": self.player}))
        self.assertEqual(one["containers"], 1)
        self.assertTrue(one["backup"].endswith("-Player.zip"))
        with zipfile.ZipFile(os.path.join(self.backups, one["backup"])) as z:
            self.assertEqual({n.split("/")[2] for n in z.namelist()}, {self.S.container_dir_name("Player")})
        time.sleep(1.05)        # a backup's name has the time to the second
        every = self.wait(self.call("POST", "saves/backup", {}))
        self.assertEqual(every["containers"], 2)
        backups = self.call("GET", "saves/list")["backups"]
        self.assertEqual([b["name"] for b in backups], [every["backup"], one["backup"]])
        self.assertEqual(sorted(c["name"] for c in backups[0]["containers"]), ["Player", "SARC0015"])
        self.assertEqual(backups[1]["kind"], "manual")
        self.refused("POST", "saves/backup", {"id": "0009000000000001/cfg/Nope~0"}, 404)

    def test_backup_of_nothing_is_refused(self):
        empty = tempfile.TemporaryDirectory(prefix="cognac-library-empty-")
        self.addCleanup(empty.cleanup)
        ctx = common.Context(settings_dir=empty.name, can_run=False)
        with self.assertRaises(ApiError) as caught:
            library.routes(ctx)[("POST", "/api/library/saves/backup")]({})
        self.assertEqual(caught.exception.status, 404)

    def test_restore_needs_the_confirmation_and_backs_up_first(self):
        saved = self.wait(self.call("POST", "saves/backup", {}))["backup"]
        blob = os.path.join(self.root, *self.player.split("/"), "v1", "0")
        with open(blob, "wb") as f:
            f.write(b"changed")
        self.refused("POST", "saves/restore", {"name": saved}, 400)
        self.refused("POST", "saves/restore", {"name": saved, "confirm": "yes"}, 400)
        for name in ("nope.zip", "..\\" + saved, os.path.join(self.backups, saved), "deleted"):
            self.refused("POST", "saves/restore", {"name": name, "confirm": True}, 404)
        time.sleep(1.05)
        answer = self.call("POST", "saves/restore", {"name": saved, "confirm": True})
        self.assertEqual(sorted(answer["containers"]), ["Player", "SARC0015"])
        result = self.wait(answer)
        with open(blob, "rb") as f:
            self.assertEqual(f.read(), PLAIN)
        self.assertTrue(result["before"].endswith("-before-restore.zip"))
        before = os.path.join(self.backups, result["before"])
        with zipfile.ZipFile(before) as z:
            self.assertIn(b"changed", [z.read(n) for n in z.namelist()])
        kinds = {b["name"]: b["kind"] for b in self.call("GET", "saves/list")["backups"]}
        self.assertEqual(kinds[result["before"]], "before-restore")

    def test_a_backup_that_is_not_one_is_refused(self):
        os.makedirs(self.backups, exist_ok=True)
        with zipfile.ZipFile(os.path.join(self.backups, "evil.zip"), "w") as z:
            z.writestr("../../x/y/z/w", b"1")
        with open(os.path.join(self.backups, "junk.zip"), "wb") as f:
            f.write(b"not a zip")
        rows = {b["name"]: b for b in self.call("GET", "saves/list")["backups"]}
        self.assertIn("extra entry", rows["evil.zip"]["error"])
        self.assertIn("not a ZIP", rows["junk.zip"]["error"])
        before = self.tree()
        self.refused("POST", "saves/restore", {"name": "evil.zip", "confirm": True}, 400)
        self.refused("POST", "saves/restore", {"name": "junk.zip", "confirm": True}, 400)
        self.assertEqual(self.tree(), before)

    def test_duplicate_checks_the_name(self):
        config = os.path.join(self.root, "0009000000000001", "cfg")
        before = sorted(os.listdir(config))
        for bad in ("", "a b", "../x", "a/b", "a\\b", "..", "x..y", "CON", "nul.txt", "Com1", "LPT9.sav", ".hidden",
                    "x.", "é", "a:b", "a*b", "x" * 257):
            with self.assertRaises(ApiError, msg=bad) as caught:
                self.call("POST", "saves/duplicate", {"id": self.player, "name": bad})
            self.assertEqual(caught.exception.status, 400, bad)
        self.assertEqual(sorted(os.listdir(config)), before)
        answer = self.call("POST", "saves/duplicate", {"id": self.player, "name": "Player_copy"})
        self.assertEqual(answer["id"], f"0009000000000001/cfg/{self.S.container_dir_name('Player_copy')}")
        copy = self.by_name()["Player_copy"]
        self.assertEqual((copy["version"], copy["size"]), (1, len(PLAIN) + 296))
        self.refused("POST", "saves/duplicate", {"id": self.player, "name": "Player_copy"}, 409)
        self.refused("POST", "saves/duplicate", {"id": self.player, "name": "SARC0015"}, 409)
        self.refused("POST", "saves/duplicate", {"id": "0009000000000001/cfg/Nope~1", "name": "New"}, 404)

    def test_delete_moves_the_folder_and_needs_the_confirmation(self):
        self.refused("POST", "saves/delete", {"id": self.story}, 400)
        answer = self.call("POST", "saves/delete", {"id": self.story, "confirm": True})
        self.assertTrue(answer["moved_to"].startswith(os.path.join("save-backups", "deleted")))
        moved = os.path.join(self.data, answer["moved_to"])
        self.assertTrue(os.path.isfile(os.path.join(moved, "v1", "0")))
        self.assertFalse(os.path.exists(os.path.join(self.root, *self.story.split("/"))))
        self.assertEqual(set(self.by_name()), {"Player"})
        self.assertEqual(self.call("GET", "saves/list")["deleted"], 1)
        self.refused("POST", "saves/delete", {"id": self.story, "confirm": True}, 404)
        for ident in ("..", "0009000000000001/cfg/..", "0009000000000001/cfg", self.root):
            self.refused("POST", "saves/delete", {"id": ident, "confirm": True}, 404)

    def test_the_bytes_viewer_is_read_only(self):
        view = self.call("GET", "saves/blob", {"id": self.player, "index": "0"})
        self.assertTrue(view["hexdump"].startswith("00000000  41 53 41 56"))
        self.assertEqual((view["kind"], view["packed"], view["editable"]), ("asav", False, False))
        self.assertIn("checksum", view["explanation"])
        self.assertEqual(view["fields"]["slot"], "slot")
        packed = self.call("GET", "saves/blob", {"id": self.story, "index": "0"})
        self.assertTrue(packed["packed"])
        self.assertIn("Editing is not supported", packed["explanation"])
        self.refused("GET", "saves/blob", {"id": self.player, "index": "7"}, 404)
        self.refused("GET", "saves/blob", {"id": self.player, "index": "-1"}, 400)

    def test_export_and_import_go_through_the_dialog(self):
        # In preview mode the dialog does not open, so nothing is exported or imported.
        self.refused("POST", "saves/export", {"id": self.player, "index": 0}, 409)
        self.refused("POST", "saves/import", {"id": self.player, "index": 0, "confirm": True}, 409)
        out = os.path.join(self.tmp.name, "exported.bin")
        chosen = []
        self.ctx.pick_file = lambda *args, **kwargs: chosen.append(kwargs) or out
        self.assertEqual(self.call("POST", "saves/export", {"id": self.player, "index": 0}),
                         {"saved": out, "size": len(PLAIN)})
        self.assertTrue(chosen[0]["save"])
        with open(out, "rb") as f:
            self.assertEqual(f.read(), PLAIN)
        with open(out, "wb") as f:
            f.write(PLAIN + b"more")
        self.refused("POST", "saves/import", {"id": self.player, "index": 0}, 400)    # not confirmed
        answer = self.call("POST", "saves/import", {"id": self.player, "index": 0, "confirm": True})
        self.assertEqual((answer["version"], answer["size_changed"]), (2, True))
        self.assertTrue(os.path.isfile(os.path.join(self.backups, answer["backup"])))
        now = self.by_name()["Player"]
        self.assertEqual((now["version"], now["blobs"][0]["size"]), (2, len(PLAIN) + 4))
        # The dialog closed without a choice: nothing happens.
        self.ctx.pick_file = lambda *args, **kwargs: ""
        self.assertEqual(self.call("POST", "saves/export", {"id": self.player, "index": 0}), {"cancelled": True})
        # A place inside the saves folder is refused for an export.
        inside = os.path.join(self.root, "x.bin")
        self.ctx.pick_file = lambda *args, **kwargs: inside
        self.refused("POST", "saves/export", {"id": self.player, "index": 0}, 400)
        self.assertFalse(os.path.exists(inside))
        # An empty file is not a blob.
        empty = os.path.join(self.tmp.name, "empty.bin")
        open(empty, "wb").close()
        self.ctx.pick_file = lambda *args, **kwargs: empty
        self.refused("POST", "saves/import", {"id": self.player, "index": 0, "confirm": True}, 409)

    def test_one_change_at_a_time(self):
        self.assertTrue(library._saves_busy.acquire(blocking=False))
        try:
            self.refused("POST", "saves/duplicate", {"id": self.player, "name": "Again"}, 409)
            self.refused("POST", "saves/delete", {"id": self.player, "confirm": True}, 409)
        finally:
            library._saves_busy.release()

    def test_open_says_what_it_would_open_in_preview(self):
        self.assertEqual(self.call("POST", "saves/open", {"what": "backups"})["would_open"], self.backups)
        self.assertEqual(self.call("POST", "saves/open", {"what": "saves"})["would_open"], self.root)
        self.refused("POST", "saves/open", {"what": "C:\\"}, 400)


class RunningTests(SavesBase):
    def bodies(self, backup: str):
        return [
            ("saves/backup", {}),
            ("saves/backup", {"id": self.player}),
            ("saves/restore", {"name": backup, "confirm": True}),
            ("saves/duplicate", {"id": self.player, "name": "While_running"}),
            ("saves/delete", {"id": self.player, "confirm": True}),
            ("saves/export", {"id": self.player, "index": 0}),
            ("saves/import", {"id": self.player, "index": 0, "confirm": True}),
        ]

    def assert_all_refused(self, backup: str):
        self.ctx.pick_file = lambda *args, **kwargs: self.fail("a dialog opened while the game runs")
        before = self.tree()
        for action, body in self.bodies(backup):
            error = self.refused("POST", action, body, 409)
            self.assertTrue(error.message.startswith("The game is running"), error.message)
        self.assertEqual(self.tree(), before)

    def write_status(self, **changes):
        status = {"version": 1, "pid": os.getpid(), "updated_unix_ms": int(time.time() * 1000), "uptime_ms": 1000,
                  "phase": "scene", "phases": {"start": 0}, "exit_code": None, "ended": None}
        status.update(changes)
        with open(library.status_file(self.ctx), "w", encoding="utf-8", newline="\n") as f:
            json.dump(status, f)

    def test_every_change_is_refused_while_the_runner_runs(self):
        backup = self.wait(self.call("POST", "saves/backup", {}))["backup"]
        self.ctx.modules["runner"] = types.SimpleNamespace(is_running=lambda: True)
        self.assert_all_refused(backup)
        listing = self.call("GET", "saves/list")       # looking stays possible
        self.assertEqual((listing["game_running"], listing["running_reason"]), (True, "runner"))
        self.assertTrue(library.state(self.ctx)["game_running"])
        self.assertEqual(self.call("GET", "status"), {"game_running": True, "busy": True, "running_reason": "runner"})
        self.assertTrue(self.call("GET", "saves/blob", {"id": self.player, "index": "0"})["hexdump"])
        # A mod can still be switched: the runtime reads the manifests at its next start.
        write_mod(self.mods, "one", {"script": "main.lua"}, {"main.lua": b"x"})
        self.assertFalse(self.call("POST", "mods/enable", {"folder": "one", "enabled": False})["mod"]["enabled"])
        self.ctx.modules["runner"] = types.SimpleNamespace(is_running=lambda: False)
        self.assertFalse(self.call("GET", "status")["game_running"])

    def test_the_status_file_of_a_live_run_counts(self):
        backup = self.wait(self.call("POST", "saves/backup", {}))["backup"]
        self.assertTrue(library._inside(library.status_file(self.ctx), self.tmp.name))
        self.write_status()
        self.assertEqual(library.running_reason(self.ctx), "status")
        self.assert_all_refused(backup)
        for ended in ({"ended": 1764600000000}, {"exit_code": 0},
                      {"updated_unix_ms": int(time.time() * 1000) - 3600 * 1000}, {"pid": 0}, {"pid": "1"}):
            self.write_status(**ended)
            self.assertIsNone(library.running_reason(self.ctx), ended)
        self.write_status(ended=1)
        self.call("POST", "saves/duplicate", {"id": self.player, "name": "After_the_run"})
        self.assertIn("After_the_run", self.by_name())

    def test_the_shader_preparation_is_said_as_what_it_is(self):
        backup = self.wait(self.call("POST", "saves/backup", {}))["backup"]
        self.ctx.modules["runner"] = types.SimpleNamespace(is_running=lambda: True, busy_kind=lambda: "prepare")
        self.ctx.pick_file = lambda *args, **kwargs: self.fail("a dialog opened during the preparation")
        before = self.tree()
        for action, body in self.bodies(backup):
            error = self.refused("POST", action, body, 409)
            self.assertTrue(error.message.startswith('Shader preparation is running'), error.message)
        self.assertEqual(self.tree(), before)
        self.assertEqual(self.call("GET", "status"), {"game_running": False, "busy": True, "running_reason": "prepare"})
        state = library.state(self.ctx)
        self.assertEqual((state["game_running"], state["busy"], state["running_reason"]), (False, True, "prepare"))

    def test_a_game_the_process_list_shows_counts_outside_tests(self):
        # A leonida.exe that writes no status file (a direct `leonida.exe run`, or a scripted start before its first
        # write): ctx.game_running() sees it in the process list. A test's context never asks the PC itself, so
        # the context is told to be the user's own here, and its answer is made up.
        backup = self.wait(self.call("POST", "saves/backup", {}))["backup"]
        self.ctx.isolated = False
        self.ctx.game_running = lambda: True
        with mock.patch.object(library, "_status_says_running", return_value=False):
            self.assertEqual(library.running_reason(self.ctx), "process")
            self.assert_all_refused(backup)
            self.ctx.game_running = lambda: False
            self.assertIsNone(library.running_reason(self.ctx))
        self.ctx.isolated = True

    def test_a_runner_that_fails_does_not_hide_the_status_file(self):
        def broken():
            raise RuntimeError("runner broke")
        self.ctx.modules["runner"] = types.SimpleNamespace(is_running=broken)
        with contextlib.redirect_stderr(io.StringIO()):     # the traceback it prints is expected here
            self.assertIsNone(library.running_reason(self.ctx))
            self.write_status()
            self.assertEqual(library.running_reason(self.ctx), "status")


# ---------------------------------------------------------------- the module as the server sees it

class PackageTests(SavesBase):
    """A Cognac package as the active runtime: its own saves and backups, and the files it loads instead of mod.json mods.
    The containers of SavesBase stay in the launcher's data folder: they are the other runtime's, and nothing here may
    list or change them."""

    def setUp(self):
        super().setUp()
        self.other = self.tree()
        self.package = os.path.join(self.tmp.name, "Cognac package")
        self.settings = {"mods": "1"}
        for name, data in (("bin/Cognac.exe", b"E"), ("mods/Trainer.asi", b"T" * 13), ("mods/readme.txt", b"r")):
            path = os.path.join(self.package, *name.split("/"))
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(data)
        self.ctx.modules["runtimes"] = types.SimpleNamespace(
            active=lambda ctx: {"id": "p1", "adapter": "cognac-package", "path": self.package, "version": "v1.5.0.0",
                                "exe": os.path.join(self.package, "bin", "Cognac.exe"), "status": "supported"},
            _ve_read=lambda root: dict(self.settings))
        self.root = self.S.saves_root(self.package)
        self.own = self.make("Mine", [("Save Game Data", PLAIN), ("Save Game Header", b"h" * 296)])

    def others(self) -> dict:
        return {path: value for path, value in self.tree().items() if not path.startswith("Cognac package")}

    def test_the_saves_are_the_packages_own(self):
        data = self.call("GET", "saves/list")
        self.assertTrue(data["package"])
        self.assertEqual([c["name"] for c in data["containers"]], ["Mine"])
        self.assertEqual(data["root"], os.path.join(self.package, "data", "7952987A", "saves"))
        self.assertEqual(data["data_dir"], os.path.join(self.package, "data"))
        self.assertEqual(library.state(self.ctx)["data_dir"], os.path.join(self.package, "data"))

    def test_a_backup_and_a_restore_stay_in_the_package(self):
        backups = os.path.join(self.package, "data", "save-backups")
        saved = self.wait(self.call("POST", "saves/backup", {"id": self.own}))["backup"]
        self.assertEqual(os.listdir(backups), [saved])
        answer = self.call("POST", "saves/delete", {"id": self.own, "confirm": True})
        self.assertTrue(os.path.isfile(os.path.join(self.package, "data", answer["moved_to"], "v1", "0")), answer)
        self.assertEqual(self.by_name(), {})
        time.sleep(1.05)                                        # (backups are named by the second)
        self.wait(self.call("POST", "saves/restore", {"name": saved, "confirm": True}))
        self.assertEqual(list(self.by_name()), ["Mine"])
        with open(os.path.join(self.root, *self.own.split("/"), "v1", "0"), "rb") as f:
            self.assertEqual(f.read(), PLAIN)
        self.assertEqual(self.call("GET", "saves/list")["backups_dir"], backups)
        self.assertEqual(self.others(), self.other)

    def test_the_files_cognac_loads_are_listed_and_nothing_else(self):
        found = self.call("GET", "mods/list")["plugins"]
        self.assertEqual([row["name"] for row in found["files"]], ["Trainer.asi"])
        self.assertEqual(found["folder"], os.path.join(self.package, "mods"))
        self.assertTrue(found["on"] and found["exists"])
        self.settings["mods"] = "0"
        self.assertFalse(self.call("GET", "mods/list")["plugins"]["on"])
        self.assertEqual(self.others(), self.other)

    def test_settings_that_do_not_read_leave_the_page_open(self):
        def broken(root):
            raise ValueError("cognac-settings.json: not JSON")
        self.ctx.modules["runtimes"]._ve_read = broken
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertTrue(self.call("GET", "mods/list")["plugins"]["on"])

    def test_another_runtime_has_no_plugins(self):
        self.ctx.modules["runtimes"].active = lambda ctx: {"id": "x", "adapter": "leonida", "path": self.package}
        self.assertIsNone(self.call("GET", "mods/list")["plugins"])
        data = self.call("GET", "saves/list")
        self.assertFalse(data["package"])
        self.assertEqual({c["name"] for c in data["containers"]}, {"Player", "SARC0015"})


class ShapeTests(Base):
    def test_routes_are_the_servers_shape(self):
        self.assertTrue(self.routes)
        for (method, path), handler in self.routes.items():
            self.assertIn(method, ("GET", "POST"))
            self.assertTrue(re.fullmatch(r"/api/library/[a-z0-9][a-z0-9_/-]*", path), path)
            self.assertTrue(callable(handler))

    def test_answers_are_json(self):
        write_mod(self.mods, "one", {"script": "main.lua"}, {"main.lua": b"x"})
        for key in (("GET", "/api/library/mods/list"), ("GET", "/api/library/mods/check"),
                    ("GET", "/api/library/saves/list"), ("GET", "/api/library/status")):
            common.to_json(self.routes[key]({}))
        state = library.state(self.ctx)
        common.to_json(state)
        self.assertEqual(state["mods"], {"total": 1, "enabled": 1, "conflicts": 0, "broken": 0})
        self.assertEqual((state["mods_dir"], state["data_dir"]), (os.path.abspath(self.mods), os.path.abspath(self.data)))
        self.assertFalse(state["game_running"])

    def test_the_folders_are_inside_the_temp_tree(self):
        for path in (self.ctx.mods_dir(), self.ctx.data_root(), library.status_file(self.ctx), self.ctx.settings_dir):
            self.assertTrue(library._inside(path, self.tmp.name), path)


def tearDownModule():
    after = _fingerprint(_WATCHED)
    if after != _BEFORE:
        changed = [path for path in _WATCHED if after.get(path) != _BEFORE.get(path)]
        raise AssertionError(f"files outside the temp tree changed: {changed}")


if __name__ == "__main__":
    unittest.main()
