"""Cognac Launcher: the launcher's settings under its former name (VictoriaEngine / VICTORA) carried over once.

    python -I tests/test_cognac_rename.py -v

Only files in the temp folder are read and written.
"""
from __future__ import annotations

import importlib.util
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

BACK = Path(__file__).resolve().parents[1] / "launcher" / "cognac" / "backend"


def load(name, file):
    spec = importlib.util.spec_from_file_location(name, BACK / file)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = sys.modules.get("cognac_common") or load("cognac_common", "common.py")


class RenameFormerTests(unittest.TestCase):
    def test_names_change_and_folders_urls_stay_but_the_repository_is_renamed(self):
        record = {
            "adapter": "victoria-package", "family": "victoria-engine", "kind": "VictoriaEngine", "prefix": "VICTORIA",
            "path": "D:\\VictoriaEngine-3060", "exe": "D:\\VictoriaEngine-3060\\bin\\VictoriaEngine.exe",
            "settings": "C:\\Users\\u\\AppData\\Roaming\\Leonida\\victora", "env": "VICTORIA_PIPELINE_CAP=1",
            "url": "https://github.com/tsyeyeywy-jpg/VictoriaEngine/releases", "repo": "tsyeyeywy-jpg/VictoriaEngine",
            "asset": "https://github.com/tsyeyeywy-jpg/VictoriaEngine/releases/download/v1.3.0/VictoriaEngine-1.3.0.zip",
            "profile_name": "VictoriaEngine Quality", "title": "VICTORA Engine Launcher",
        }
        out = json.loads(common.rename_former(json.dumps(record).encode()))
        self.assertEqual(out["adapter"], "cognac-package")
        self.assertEqual(out["family"], "cognac-engine")
        self.assertEqual(out["kind"], "Cognac")
        self.assertEqual(out["prefix"], "COGNAC")
        self.assertEqual(out["path"], "D:\\VictoriaEngine-3060")
        self.assertEqual(out["exe"], "D:\\VictoriaEngine-3060\\bin\\Cognac.exe")
        self.assertEqual(out["settings"], "C:\\Users\\u\\AppData\\Roaming\\Leonida\\cognac")
        self.assertEqual(out["env"], "COGNAC_PIPELINE_CAP=1")
        self.assertEqual(out["url"], "https://github.com/tsyeyeywy-jpg/CognacEngine/releases")
        self.assertEqual(out["repo"], "tsyeyeywy-jpg/CognacEngine")
        # The renamed repository, but a release's file keeps the name it was published under.
        self.assertEqual(out["asset"], "https://github.com/tsyeyeywy-jpg/CognacEngine/releases/download/v1.3.0/"
                                       "VictoriaEngine-1.3.0.zip")
        self.assertEqual(out["profile_name"], "Cognac Quality")
        self.assertEqual(out["title"], "Cognac Launcher")

    def test_text_without_the_former_name_is_unchanged(self):
        data = "Профиль «Чистый» · 1712x960 · DLSS K".encode()
        self.assertEqual(common.rename_former(data), data)


class AdoptFormerSettingsTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = self.tmp.name
        self.former = os.path.join(self.root, "victora")
        os.makedirs(os.path.join(self.former, "backup-1"))
        with open(os.path.join(self.former, "runtimes.json"), "w", encoding="utf-8") as f:
            json.dump({"active": {"adapter": "victoria-package", "path": "D:\\VictoriaEngine-3060"}}, f)
        with open(os.path.join(self.former, "backup-1", "old.json"), "w", encoding="utf-8") as f:
            f.write('{"adapter": "victoria-package"}')

    def tearDown(self):
        self.tmp.cleanup()

    def test_copies_once_and_keeps_the_former_folder(self):
        self.assertTrue(common.adopt_former_settings(self.root))
        now = os.path.join(self.root, "cognac")
        with open(os.path.join(now, "runtimes.json"), encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"active": {"adapter": "cognac-package", "path": "D:\\VictoriaEngine-3060"}})
        # Only the top folder's files are read anew; a backup inside it is copied as it was.
        with open(os.path.join(now, "backup-1", "old.json"), encoding="utf-8") as f:
            self.assertEqual(f.read(), '{"adapter": "victoria-package"}')
        with open(os.path.join(self.former, "runtimes.json"), encoding="utf-8") as f:
            self.assertIn("victoria-package", f.read())
        # A second start finds the new folder and leaves it alone, also after the user changed it.
        with open(os.path.join(now, "runtimes.json"), "w", encoding="utf-8") as f:
            f.write("{}")
        self.assertFalse(common.adopt_former_settings(self.root))
        with open(os.path.join(now, "runtimes.json"), encoding="utf-8") as f:
            self.assertEqual(f.read(), "{}")
        self.assertEqual(sorted(os.listdir(self.root)), ["cognac", "victora"])

    def test_nothing_to_adopt(self):
        empty = os.path.join(self.root, "empty")
        os.makedirs(empty)
        self.assertFalse(common.adopt_former_settings(empty))
        self.assertEqual(os.listdir(empty), [])


if __name__ == "__main__":
    unittest.main()
