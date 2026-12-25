"""Exercise Steam writes on synthetic profiles only, plus the local signed update feed."""
import base64
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

BACKEND = Path(__file__).resolve().parents[1] / "launcher/cognac/backend"
if "cognac_common" not in sys.modules:
    spec = importlib.util.spec_from_file_location("cognac_common", BACKEND / "common.py")
    common = sys.modules["cognac_common"] = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(common)
common = sys.modules["cognac_common"]
steam = common.load_by_path("cognac_steam", str(BACKEND / "steam_shortcut.py"))
updates = common.load_by_path("cognac_desktop_updates_test", str(BACKEND / "updates.py"))


class SteamTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve() / "Мои игры"
        self.root.mkdir()
        (self.root / "CognacLauncher.exe").touch()
        self.ctx = common.Context(str(self.root), str(self.root / "config"), can_run=True)
        self.ctx.isolated = False
        self.file = self.root / "shortcuts.vdf"
        self.other = self.root / "second.vdf"
        for name, val in (("profiles", ({"11":self.file, "22":self.other}, "11")), ("running", False)):
            mock = patch.object(steam, name, return_value=val)
            self.addCleanup(mock.stop)
            setattr(self, name, mock.start())
        self.old = (steam.HEADER + b"\x003\x00\x01AppName\x00Other\x00\x00tags\x00\x010\x00"
                    + "Избранное".encode() + b"\x00\x08\x08\x08\x08")

    def add(self, **fields):
        return steam.request(self.ctx, dict(action="add", **fields))["status"]

    def test_append_preserves_original_bytes_and_tags(self):
        self.file.write_bytes(self.old)
        self.assertEqual(self.add(), "added")
        data = self.file.read_bytes()
        self.assertTrue(data.startswith(self.old[:-2]))
        self.assertEqual(next(self.root.glob("*.bak")).read_bytes(), self.old)
        _, records = steam._parse(data)
        self.assertEqual(list(records), [b"3", b"4"])
        self.assertEqual(records[b"4"][b"launchoptions"], b"--play")
        self.assertEqual(records[b"4"][b"exe"], ('"' + str(self.root / "CognacLauncher.exe") + '"').encode())
        self.assertEqual(records[b"4"][b"appid"][-1] >> 7, 1)
        self.assertEqual(self.add(), "present")
        self.assertEqual(self.file.read_bytes(), data)
        self.assertEqual(len(list(self.root.glob("*.bak"))), 1)

    def test_queue_remembers_requested_profile_and_waits_for_exit(self):
        self.running.return_value = True
        self.assertEqual(self.add(account="22"), "queued")
        steam.poll(self.ctx)
        self.assertFalse(self.other.exists())
        self.assertEqual(steam.request(self.ctx)["status"], "queued")
        self.running.return_value = False
        steam.poll(self.ctx)
        self.assertFalse(self.file.exists())
        self.assertIn(b"Cognac City", self.other.read_bytes())
        self.assertEqual(steam.request(self.ctx)["status"], "ready")

    def test_cancel(self):
        self.running.return_value = True
        self.assertEqual(self.add(), "queued")
        steam.request(self.ctx, {"action":"cancel"})
        self.running.return_value = False
        steam.poll(self.ctx)
        self.assertFalse(self.file.exists())

    def test_no_write_if_steam_restarts(self):
        self.running.side_effect = [False, False, True]
        self.assertEqual(self.add(), "queued")
        self.assertFalse(self.file.exists())

    def test_invalid_profile_and_preview(self):
        self.assertRaises(common.ApiError, self.add, account="../11")
        self.profiles.return_value = ({"11":self.file,"22":self.other}, None)
        self.assertRaises(common.ApiError, self.add)
        self.ctx.isolated = True
        self.assertRaises(common.ApiError, self.add, account="11")
        self.assertFalse(self.file.exists())

    def test_corrupt_file_untouched(self):
        for bad in [b"", self.old[:-2], self.old + b"garbage", self.old.replace(b"\x01App", b"\xffApp")]:
            self.file.write_bytes(bad)
            self.assertRaises(common.ApiError, self.add)
            self.assertEqual(self.file.read_bytes(), bad)

    def test_steam_concurrent_edit(self):
        self.file.write_bytes(self.old)
        def running():
            if list(self.root.glob("*.bak")):
                self.file.write_bytes(b"changed")
            return False
        self.running.side_effect = running
        self.assertRaises(common.ApiError, self.add)
        self.assertEqual(self.file.read_bytes(), b"changed")


class LocalFeed(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.index = self.folder / "desktop-release.json"
        self.key = self.folder / "pub.json"
        self.seed = os.urandom(32)
        public = updates.ed25519.public_key(self.seed)
        self.key.write_text(json.dumps({"id":updates.key_id(public), "public":public.hex()}))
        for mock in [patch.object(updates, "DESKTOP_PIN", self.key),
                     patch.object(updates, "desktop_index", return_value=self.index)]:
            mock.start()
            self.addCleanup(mock.stop)
        self.data = {"format":1,"product":"Cognac Desktop","version":"999.1.2",
                     "released":"2026-12-26","size":3,"sha256":hashlib.sha256(b"abc").hexdigest()}

    def stage(self):
        raw = json.dumps(self.data).encode()
        self.index.write_text(json.dumps({"payload":base64.b64encode(raw).decode(),
                                          "signature":updates.signature_line(self.seed, raw)}))

    def test_current_version_and_invalid_signer(self):
        self.data["version"] = common.VERSION
        self.stage()
        self.assertIsNone(updates.desktop_release())
        self.seed = os.urandom(32)
        self.stage()
        self.assertRaises(updates.UpdateError, updates.desktop_release)

    def test_asset_integrity_and_changed_index(self):
        self.stage()
        manifest = updates.desktop_release()
        src = self.folder / manifest["launcher"]["asset"]["name"]
        src.write_bytes(b"abc")
        target = self.folder / "release.zip"
        updates._copy_desktop(manifest, target, lambda *args: None)
        self.assertEqual(target.read_bytes(), b"abc")
        src.write_bytes(b"abZ")
        self.assertRaises(updates.UpdateError, updates._copy_desktop, manifest, self.folder/"bad", lambda *a:None)
        self.data["version"] = "999.1.3"
        self.stage()
        self.assertRaises(updates.UpdateError, updates._copy_desktop, manifest, self.folder/"bad2", lambda *a:None)

