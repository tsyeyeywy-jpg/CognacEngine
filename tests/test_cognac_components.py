from pathlib import Path
import hashlib,importlib.util,json,sys,tempfile,unittest,zipfile
from types import SimpleNamespace
BACK = Path(__file__).resolve().parents[1]/"launcher/cognac/backend"


def load(name, file):
    spec=importlib.util.spec_from_file_location(name, BACK/file)
    module=importlib.util.module_from_spec(spec)
    sys.modules[name]=module
    spec.loader.exec_module(module)
    return module


if "cognac_common" not in sys.modules:
    load("cognac_common","common.py")
c=load("ve_component_test","components.py")
worker=load("ve_update_test","update_worker.py")


class Packages(unittest.TestCase):
    def test_updates_come_only_from_signed_manifests(self):
        # 1.4.0 dropped the unsigned path (a GitHub asset digest alone): the version check and the update of
        # launcher 1.3.0's routes answer from backend/updates.py, which installs only signed releases.
        self.assertFalse(hasattr(c, "release"))
        calls = []
        updates = SimpleNamespace(
            status=lambda ctx: {"launcher": {"latest": "9.0.0", "available": True, "portable": True, "size": 5}},
            apply=lambda ctx, body: calls.append(body) or {"job": "j1"})
        ctx = SimpleNamespace(can_run=True, isolated=False, module=lambda name: updates if name == "updates" else None)
        self.assertEqual(c.check(ctx), dict(current=c.common.VERSION, latest="9.0.0", available=True, portable=True,
                                            size=5, signed=True))
        self.assertEqual(c.update(ctx, {"version": "9.0.0", "sha": "x" * 64}), {"job": "j1"})
        self.assertEqual(calls, [{"what": "launcher"}])
        preview = SimpleNamespace(can_run=False, isolated=True, module=lambda name: updates)
        self.assertFalse(c.check(preview)["available"])

    def test_only_pinned_files(self):
        self.assertEqual(len(c.CATALOG),9)
        for info in c.CATALOG.values():
            for item in info["files"]:
                self.assertRegex(item["sha"],"^[a-f0-9]{64}$")
                self.assertTrue(worker.safe(item["path"]))
                self.assertTrue((info["archive"] or item)["url"].startswith("https://"))

    def test_import_rejects_wrong_library(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            (root/"nvngx_dlss.dll").write_bytes(b"not a dll")
            with self.assertRaises(c.Error):
                c.prepare("dlss",root,root)

    def test_traversal_and_rollback(self):
        for bad in ("../bin","/file","a\\file","a/../b","python/x:stream","foo/NUL.txt","c:/abc","a./b"):
            self.assertFalse(worker.safe(bad))
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp).resolve()
            with self.assertRaises(c.Error):
                c.within(root,"../bad")
            (root/"old").write_bytes(b"old")
            (root/"stage").mkdir()
            (root/"stage/old").write_bytes(b"new")
            with self.assertRaises(OSError):
                worker.apply(root,root/"stage",["old","absent"],root/"bak")
            self.assertEqual((root/"old").read_bytes(),b"old")

    def test_no_runtime_from_update(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            payload={"Cognac.exe":b"starter","python/python.exe":b"python",
                     "launcher/cognac/server.py":b"server","launcher/cognac/backend/common.py":b'VERSION = "1.3.0"',
                     "runtime/bin/test":b"unexpected","mods/test":b"unexpected"}
            archive=root/"test.zip"
            with zipfile.ZipFile(archive,"w") as z:
                for n, data in payload.items():
                    z.writestr("Cognac/"+n,data)
                z.writestr("Cognac/SHA256SUMS.txt","".join(hashlib.sha256(v).hexdigest()+"  "+k+"\n" for k,v in payload.items()))
            files=worker.unpack(archive,root/"stage",c.sha(archive),"1.3.0")
            self.assertEqual(set(files), {"Cognac.exe", "python/python.exe", "launcher/cognac/server.py", "launcher/cognac/backend/common.py", "SHA256SUMS.txt"})
            self.assertFalse((root/"stage/runtime").exists())
