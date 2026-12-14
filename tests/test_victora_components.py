from pathlib import Path
import hashlib,importlib.util,json,sys,tempfile,unittest,zipfile
from types import SimpleNamespace
BACK = Path(__file__).resolve().parents[1]/"launcher/victora/backend"


def load(name, file):
    spec=importlib.util.spec_from_file_location(name, BACK/file)
    module=importlib.util.module_from_spec(spec)
    sys.modules[name]=module
    spec.loader.exec_module(module)
    return module


if "victora_common" not in sys.modules:
    load("victora_common","common.py")
c=load("ve_component_test","components.py")
worker=load("ve_update_test","update_worker.py")


class Packages(unittest.TestCase):
    def test_release_digest_version_and_owner(self):
        tag="v8.1.0"
        name="VictoriaEngine-8.1.0-win64-portable.zip"
        url="https://github.com/"+c.REPO+"/releases/download/"+tag+"/"+name
        asset=dict(name=name,browser_download_url=url,digest="sha256:"+"a"*64,size=1)
        data=dict(tag_name=tag,assets=[asset])
        self.assertTrue(c.release(data)["available"])
        self.assertFalse(c.release(dict(tag_name="v1.0.0"))["available"])
        for k,v in (("digest",""),("browser_download_url","https://other.invalid/"+name)):
            with self.assertRaises(c.Error):
                c.release(dict(data,assets=[dict(asset,**{k:v})]))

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
            payload={"VictoriaEngine.exe":b"starter","python/python.exe":b"python",
                     "launcher/victora/server.py":b"server","launcher/victora/backend/common.py":b'VERSION = "1.3.0"',
                     "runtime/bin/test":b"unexpected","mods/test":b"unexpected"}
            archive=root/"test.zip"
            with zipfile.ZipFile(archive,"w") as z:
                for n, data in payload.items():
                    z.writestr("VictoriaEngine/"+n,data)
                z.writestr("VictoriaEngine/SHA256SUMS.txt","".join(hashlib.sha256(v).hexdigest()+"  "+k+"\n" for k,v in payload.items()))
            files=worker.unpack(archive,root/"stage",c.sha(archive),"1.3.0")
            self.assertEqual(set(files), {"VictoriaEngine.exe", "python/python.exe", "launcher/victora/server.py", "launcher/victora/backend/common.py", "SHA256SUMS.txt"})
            self.assertFalse((root/"stage/runtime").exists())
