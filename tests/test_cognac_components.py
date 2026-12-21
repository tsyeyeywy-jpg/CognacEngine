from pathlib import Path
import hashlib,importlib.util,io,json,os,struct,sys,tempfile,unittest,zipfile
from types import SimpleNamespace
from unittest import mock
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

# Small made-up bytes that stand for a pinned library in a test (nothing of NVIDIA's, nothing of openNR's).
GOOD=b"MZ a made-up library for the tests of the Cognac Launcher\n"*40
# Made-up files for the library that is taken by its signature, with what Windows is made to say of each (trust()).
WARP=b"MZ made up: the library of Frame Warp\n"*30
BARE=b"MZ made up: signed by NVIDIA, its version resource names nothing\n"*30
DLSS=b"MZ made up: another library of NGX\n"*30
ALIEN=b"MZ made up: signed by somebody else\n"*30
BROKEN=b"MZ made up: changed after it was signed\n"*30
PLAIN=b"MZ made up: a 64-bit DLL nobody signed\n"*30
X86=b"MZ made up: a 32-bit DLL of NVIDIA\n"*30
TOOL=b"MZ made up: a program of NVIDIA, not a DLL\n"*30
NVML=b"MZ made up: a library of NVIDIA's driver\n"*30
STREAM=b"MZ made up: a library of Streamline\n"*30
NVAPI=b"MZ made up: a part of NVIDIA's driver that names itself only by its file\n"*30
CALLED=b"MZ made up: the library of Frame Warp under the name it was built with\n"*30
NVIDIA="NVIDIA Corporation"
VERDICTS={WARP:(NVIDIA,{"names":{"ProductName":"NVIDIA Reflex Latewarp","InternalName":"LATEWARP",
                                 "OriginalFilename":"CL 40000001","FileVersion":"1,2,3,4"}}),
          BARE:(NVIDIA,{"names":{"OriginalFilename":"CL 40000002"}}),
          DLSS:(NVIDIA,{"names":{"ProductName":"NVIDIA Deep Learning SuperSampling","InternalName":"DLSS"}}),
          ALIEN:("Somebody Else Ltd",{}),BROKEN:("invalid",{}),PLAIN:("unsigned",{}),
          X86:(NVIDIA,{"machine":"x86"}),TOOL:(NVIDIA,{"dll":False}),GOOD:(NVIDIA,{}),
          NVML:(NVIDIA,{"names":{"ProductName":"NVIDIA Management Library 610.88","FileVersion":"8.17.16.1088"}}),
          STREAM:(NVIDIA,{"names":{"ProductName":"NVIDIA STREAMLINE PRODUCTION","InternalName":"sl.interposer"}}),
          NVAPI:(NVIDIA,{"names":{"OriginalFilename":"nvapi64.dll","FileVersion":"32.0.16.1088"}}),
          CALLED:(NVIDIA,{"names":{"OriginalFilename":"NVNGX_LateWarp.dll"}})}
# The folder of NVIDIA's NGX models is this PC's own: no test looks into it (the shipped path is checked as text).
NGX_MODELS=c.IMPORTS["latewarp"]["system"]
c.IMPORTS["latewarp"]["system"]=str(Path(tempfile.gettempdir())/"cognac-tests-no-such-folder-of-ngx-models")
NVIDIA_SHA="2BC19BC09A7B89DD44F73E2AC0108FCC586E2154BDD0830F242F4F040E28789F"
OPENNR_SHA="CDFA6C1EC784867182164C7836F324F087B5C9F374D0C9FE46F54999FEABF3ED"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def package(tmp):
    """<tmp>/runtime/bin of a made-up Cognac package: only what components.py touches."""
    root=Path(tmp).resolve()/"runtime/bin"
    root.mkdir(parents=True)
    return root


def tree(folder):
    return {p.relative_to(folder).as_posix(): p.read_bytes() for p in sorted(folder.rglob("*")) if p.is_file()}


def staged(root):
    """The staging folders left beside the runtime's bin (none after any outcome)."""
    return [p.name for p in root.parent.iterdir() if p.name.startswith(".ve-stage-")]


def launcher(root, pc=None, pick="", **more):
    """What components.py asks of the launcher, made up: the active runtime is the package of `root` (None: not a
    Cognac package), hardware.pc answers `pc` (None: that module did not load; an exception is raised), and the file
    dialog answers `pick`. Nothing of this PC is read, nothing is started."""
    record={"adapter":"cognac-package","path":str(root.parent),"status":"ok"} if root else None
    runtimes=SimpleNamespace(active=lambda ctx: record,
                             CognacRuntime=lambda: SimpleNamespace(detect=lambda path: [record]))

    def answer(ctx):
        if isinstance(pc,Exception):
            raise pc
        return pc
    hardware=None if pc is None else SimpleNamespace(pc=answer)
    asked=[]
    ctx=SimpleNamespace(can_run=True,isolated=False,asked=asked,jobs=SimpleNamespace(running=lambda: False),
                        module=lambda name: {"runtimes":runtimes,"hardware":hardware}.get(name),
                        require_no_game=lambda what: None,
                        pick_file=lambda title,initial,kinds: asked.append(title) or str(pick))
    for key,value in more.items():
        setattr(ctx,key,value)
    return ctx


def pc(cls="rtx30", source="nvml", arch="ampere", driver="610.88", model="RTX 3060", vendor="nvidia",
       features=("frame-warp","neural-rendering"), log=None, fixture=None):
    """An answer of hardware.pc, made up, with the keys the real one has for what components.py reads (its "error"
    is the hardware probe's own, None when the probe answered). features None: not a Cognac package."""
    return {"adapter":{"id":"pci-10de-2504-00000000-0","name":"NVIDIA GeForce "+model,"model":model,"vendor":vendor,
                       "kind":"discrete","class":cls,"class_source":source,"architecture":arch,"driver":driver,
                       "vram_gb":12,"laptop":False},
            "runtime":{"active":False} if features is None else {"active":True,"features":list(features)},
            "log":log,"fixture":fixture,"error":None,"source":"dxgi"}


def pinned(key, data):
    """The pin of an import-only file moved onto small made-up bytes for one test. The shipped SHA-256 and size are
    not changed, and no made-up hash is ever shipped."""
    return mock.patch.dict(c.IMPORTS[key],sha=digest(data),size=len(data) if c.IMPORTS[key]["size"] else None)


def trust(verdicts=VERDICTS):
    """In place of authenticode.signature and .described for made-up files: `verdicts` maps a file's bytes to (who
    signed it, or "invalid" / "unsigned"; what described() says besides a 64-bit DLL without a version resource).
    Any other file is no program and has no signature. Windows itself is asked nothing."""
    def signature(path):
        signer=(verdicts.get(Path(path).read_bytes()) or ("unsigned",))[0]
        if signer=="unsigned":
            return {"state":"unsigned","signer":"","detail":"подписи Authenticode нет"}
        if signer=="invalid":
            return {"state":"invalid","signer":NVIDIA,
                    "detail":"подпись не принята Windows: файл изменён после подписания (TRUST_E_BAD_DIGEST)"}
        return {"state":"valid","signer":signer,"detail":"подпись действительна, подписал "+signer}

    def described(path):
        found=verdicts.get(Path(path).read_bytes())
        return {"machine":"x64","dll":True,"names":{},**found[1]} if found else {"machine":"","dll":None,"names":{}}
    c.SIGNED.clear()
    return mock.patch.multiple(c.authenticode,signature=signature,described=described)


def download(answers):
    """In place of components.fetch: writes what a download of that address would have left. Never the network."""
    def fake(url, dest, expected, limit=0):
        dest.write_bytes(answers[url])
    return mock.patch.object(c,"fetch",fake)


def demo(archive=None):
    """A made-up entry of the download catalog for one test (example.invalid is answered by no network)."""
    file={"path":"demo.dll","sha":digest(GOOD)}
    if archive is None:
        file["url"]="https://example.invalid/demo.dll"
    else:
        file["member"]="bin/demo.dll"
    entry={"title":"Demo","folder":"demo","description":"","optional":True,"files":[file],
           "archive":None if archive is None else {"url":"https://example.invalid/demo.zip","digest":digest(archive)}}
    return mock.patch.dict(c.CATALOG,{"demo":entry})


def zipped(files):
    out=io.BytesIO()
    with zipfile.ZipFile(out,"w") as z:
        for name,data in files.items():
            z.writestr(name,data)
    return out.getvalue()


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
        # The nine downloads. The import-only files (IMPORTS) are apart: they have no address to download from.
        self.assertEqual(len(c.CATALOG),9)
        self.assertNotIn("import-only",c.CATALOG)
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
        # What the worker asks of a launcher release today (update_worker.REQUIRED: the native window's program,
        # pipe.py and the worker itself joined the list), with a runtime file and a mod that an update never installs.
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            payload={"CognacLauncher.exe":b"window","python/python.exe":b"python",
                     "launcher/cognac/server.py":b"server","launcher/cognac/pipe.py":b"pipe",
                     "launcher/cognac/backend/common.py":b'VERSION = "1.3.0"',
                     "launcher/cognac/backend/update_worker.py":b"worker",
                     "runtime/bin/test":b"unexpected","mods/test":b"unexpected"}
            self.assertLessEqual(set(worker.REQUIRED),set(payload))
            archive=root/"test.zip"
            with zipfile.ZipFile(archive,"w") as z:
                for n, data in payload.items():
                    z.writestr("Cognac/"+n,data)
                z.writestr("Cognac/SHA256SUMS.txt","".join(hashlib.sha256(v).hexdigest()+"  "+k+"\n" for k,v in payload.items()))
            files=worker.unpack(archive,root/"stage",c.sha(archive),"1.3.0")
            self.assertEqual(set(files), set(worker.REQUIRED)|{"SHA256SUMS.txt"})
            self.assertFalse((root/"stage/runtime").exists())
            self.assertFalse((root/"stage/mods").exists())


class Downloads(unittest.TestCase):
    """The installer of the downloaded components, with made-up entries and no network: a download that was cut
    short, a broken archive or another hash installs nothing and leaves what was there."""

    def refused(self, root, answers, words):
        before=tree(root.parent)
        with download(answers), self.assertRaises(c.Error) as stopped:
            c.install(launcher(root),{"id":"demo"})
        self.assertIn(words,stopped.exception.message)
        self.assertEqual(tree(root.parent),before)       # the old file as it was, no backup, nothing half-written
        self.assertEqual(staged(root),[])
        self.assertFalse(c.LOCK.locked())

    def test_an_interrupted_download_is_refused_and_nothing_changes(self):
        with tempfile.TemporaryDirectory() as tmp, demo():
            root=package(tmp)
            (root/"demo").mkdir()
            (root/"demo/demo.dll").write_bytes(b"what was there")
            for short in (GOOD[:-9],GOOD[:1],b""):
                self.refused(root,{"https://example.invalid/demo.dll":short},"SHA-256")
            with download({"https://example.invalid/demo.dll":GOOD}):      # the whole file: installed, the old one kept
                answer=c.install(launcher(root),{"id":"demo"})
            self.assertTrue(next(i for i in answer["items"] if i["id"]=="demo")["ok"])
            self.assertEqual((root/"demo/demo.dll").read_bytes(),GOOD)
            kept=list((root.parent/"backup").glob("components-*/demo/demo.dll"))
            self.assertEqual([p.read_bytes() for p in kept],[b"what was there"])
            self.assertEqual(staged(root),[])

    def test_the_downloader_itself_refuses_a_body_cut_short(self):
        # components.fetch with urllib's urlopen replaced by bytes in memory: no request leaves the test.
        address="https://example.invalid/demo.dll"

        def reply(body, url=address):
            answer=io.BytesIO(body)
            answer.url=url
            return mock.patch.object(c.urllib.request,"urlopen",lambda request,timeout: answer)
        with tempfile.TemporaryDirectory() as tmp:
            with reply(GOOD):
                c.fetch(address,Path(tmp)/"whole",digest(GOOD))
            self.assertEqual((Path(tmp)/"whole").read_bytes(),GOOD)
            for name,body,url,limit in (("short",GOOD[:-9],address,400<<20),("large",GOOD,address,len(GOOD)-1),
                                        ("plain",GOOD,"http://example.invalid/demo.dll",400<<20)):
                with reply(body,url), self.assertRaises(c.Error):
                    c.fetch(address,Path(tmp)/name,digest(GOOD),limit)

    def test_a_corrupted_archive_or_a_wrong_hash_installs_nothing(self):
        archive=zipped({"bin/demo.dll":GOOD,"LICENSE.txt":b"made up"})
        address="https://example.invalid/demo.zip"
        with tempfile.TemporaryDirectory() as tmp, demo(archive):
            root=package(tmp)
            (root/"demo").mkdir()
            (root/"demo/demo.dll").write_bytes(b"what was there")
            self.refused(root,{address:archive[:len(archive)//2]},"Не удалось установить файлы")     # cut short
            self.refused(root,{address:b"PK\x03\x04 not an archive"},"Не удалось установить файлы")
            self.refused(root,{address:zipped({"bin/demo.dll":GOOD[::-1]})},"Ошибка SHA-256 для demo.dll")
            self.refused(root,{address:zipped({"bin/other.dll":GOOD})},"Не удалось установить файлы")   # no such member
            with download({address:archive}):
                c.install(launcher(root),{"id":"demo"})
            self.assertEqual((root/"demo/demo.dll").read_bytes(),GOOD)
            self.assertEqual(sorted(tree(root)),["demo/demo.dll"])              # only the pinned member, not the rest
        with tempfile.TemporaryDirectory() as tmp, demo(archive):
            # the real fetch refuses an archive whose SHA-256 is not the pinned one before anything is opened
            answer=io.BytesIO(zipped({"bin/demo.dll":GOOD,"extra":b"x"}))
            answer.url=address
            root=package(tmp)
            with mock.patch.object(c.urllib.request,"urlopen",lambda request,timeout: answer):
                with self.assertRaises(c.Error) as stopped:
                    c.install(launcher(root),{"id":"demo"})
            self.assertIn("SHA-256 загруженного файла не совпадает",stopped.exception.message)
            self.assertEqual((tree(root),staged(root)),({},[]))

    def test_a_failure_in_commit_restores_what_was_there(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=package(tmp)
            stage=root.parent/"stage"
            stage.mkdir()
            (root/"kept.dll").write_bytes(b"old")
            (stage/"0").write_bytes(b"new")
            (stage/"1").write_bytes(b"added")
            files=[(Path("kept.dll"),stage/"0"),(Path("more/added.dll"),stage/"1"),(Path("last.dll"),stage/"absent")]
            with self.assertRaises(OSError):
                c.commit(root,files,root.parent/"backup/components-1")       # the third file cannot be put in place
            self.assertEqual(tree(root),{"kept.dll":b"old"})                 # the first is back, the second is gone
            (stage/"0").write_bytes(b"new")
            (stage/"1").write_bytes(b"added")
            c.commit(root,files[:2],root.parent/"backup/components-2")
            self.assertEqual(tree(root),{"kept.dll":b"new","more/added.dll":b"added"})
            self.assertEqual(tree(root.parent/"backup/components-2"),{"kept.dll":b"old"})


class Imported(unittest.TestCase):
    """DLSS 5 Neural Rendering: the player imports a file he already has (NVIDIA's library or an openNR build may not
    be redistributed, so nothing is downloaded). Small made-up files stand for the pinned ones."""

    def test_manual_import_pins_are_separate_from_verified_downloads(self):
        nvidia,compat,warp=c.IMPORTS["nr"],c.IMPORTS["nr-compat"],c.IMPORTS["latewarp"]
        self.assertEqual(list(c.IMPORTS),["nr","nr-compat","latewarp"])
        self.assertEqual((nvidia["folder"],nvidia["file"],nvidia["size"],nvidia["version"],nvidia["sha"]),
                         ("dlss","nvngx_dlssnr.dll",266424944,"310.9.16.0",NVIDIA_SHA.lower()))
        self.assertEqual((compat["folder"],compat["file"],compat["driver"],compat["native_windows"],compat["sha"]),
                         ("dlss-nr-compat","nvngx_dlssnr.dll","610.88",True,OPENNR_SHA.lower()))
        self.assertEqual((nvidia["cards"],compat["cards"]),(["rtx50"],["rtx20","rtx30","rtx40"]))
        # The runtime refuses both routes below that driver and outside native Windows; on RTX 20/30/40 it tries
        # NVIDIA's signed file first when there is one.
        self.assertEqual((nvidia["driver"],nvidia["native_windows"],nvidia["tried_first"],nvidia["signer"],compat["signer"]),
                         ("610.88",True,["rtx20","rtx30","rtx40"],NVIDIA,None))
        # No hash is known for the library of Frame Warp: it is taken by its signature, and says so.
        self.assertEqual((warp["folder"],warp["file"],warp["accept"],warp["signer"],warp["sha"],warp["size"]),
                         ("dlss","nvngx_latewarp.dll","signature",NVIDIA,None,None))
        self.assertEqual((warp["cards"],warp["looked"],NGX_MODELS,warp["limit"]),
                         (["rtx20","rtx30","rtx40","rtx50"],["dlss",".","streamline"],
                          "C:\\ProgramData\\NVIDIA\\NGX\\models\\latewarp",512<<20))
        self.assertIn("latewarp",warp["markers"])
        self.assertEqual(warp["others"],["Deep Learning SuperSampling","Ray Reconstruction","DLSS-G","Streamline"])
        self.assertEqual({v["feature"] for v in c.IMPORTS.values()},{"neural-rendering","frame-warp"})
        for key,item in c.IMPORTS.items():
            if key!="latewarp":
                self.assertRegex(item["sha"],"^[a-f0-9]{64}$")
                self.assertNotIn("accept",item)
            self.assertTrue(worker.safe(item["folder"]+"/"+item["file"]))
            self.assertNotIn("url",item)
            self.assertNotIn("://",json.dumps(item))
            self.assertEqual(item["verified"],[])                    # nobody has verified a combination yet
        for words in ("MIT","github.com/clshortfuse/openNR","57ca170cb836f549f0e64544f282d535666b0f7d",
                      "compat-fp16-310.9.16","Visual Studio 2022","CMake 3.23","CUDA 13.4"):
            self.assertIn(words,compat["note"])
        with tempfile.TemporaryDirectory() as tmp:
            # No download: the list of the nine and "install the missing ones" never see an import-only file.
            ctx=launcher(package(tmp))
            self.assertEqual([i["id"] for i in c.listing(ctx)["items"]],list(c.CATALOG))
            with mock.patch.object(c,"fetch",side_effect=AssertionError("a download was tried")):
                with self.assertRaises(c.Error):
                    c.install(ctx,{"id":"nr"})
            # The shipped pins themselves refuse a made-up file: by its size (NVIDIA's), by its hash (openNR).
            other=Path(tmp)/"nvngx_dlssnr.dll"
            other.write_bytes(GOOD)
            with self.assertRaises(c.Error) as stopped:
                c.bring(launcher(package(Path(tmp)/"a"),pick=other),{"id":"nr"})
            self.assertIn("266 424 944",stopped.exception.message)
            with self.assertRaises(c.Error) as stopped:
                c.bring(launcher(package(Path(tmp)/"b"),pick=other),{"id":"nr-compat"})
            self.assertIn(OPENNR_SHA.lower()[:16],stopped.exception.message)
            self.assertIn(digest(GOOD)[:16],stopped.exception.message)

    def test_import_puts_the_pinned_file_into_its_own_folder(self):
        for key,folder in (("nr","dlss"),("nr-compat","dlss-nr-compat")):
            with self.subTest(key), tempfile.TemporaryDirectory() as tmp, pinned(key,GOOD), trust():
                root=package(tmp)
                source=Path(tmp)/"my files/nvngx_dlssnr.310.9.16.dll"
                source.parent.mkdir()
                source.write_bytes(GOOD)
                ctx=launcher(root,pc(),pick=source)
                answer=c.bring(ctx,{"id":key})
                self.assertEqual(answer["imported"],key)
                self.assertEqual(tree(root),{folder+"/nvngx_dlssnr.dll":GOOD})
                self.assertEqual(source.read_bytes(),GOOD)                  # copied: the player's file stays
                self.assertEqual((staged(root),len(ctx.asked)),([],1))
                self.assertFalse((root.parent/"backup").exists())           # nothing was replaced
                self.assertEqual({f["id"]:f["state"] for f in answer["neural"]["files"]}[key],"ok")
                # The pin is the rule; the signature is shown beside it where the entry names a signer (NVIDIA's
                # original), and an openNR build has none by its nature.
                self.assertEqual({f["id"]:f["lines"] for f in answer["neural"]["files"]}[key],
                                 ["Подпись NVIDIA действительна (NVIDIA Corporation)."] if key=="nr" else [])
                # "Проверить" hashes the file anew; a plain look may keep the hash of a file that looks unchanged.
                target=root/folder/"nvngx_dlssnr.dll"
                stamp=target.stat()
                target.write_bytes(GOOD[::-1])
                os.utime(target,ns=(stamp.st_atime_ns,stamp.st_mtime_ns))
                look=lambda fresh: {f["id"]:f for f in c.experimental(ctx,fresh)["neural"]["files"]}[key]     # noqa: E731
                self.assertEqual(look(True)["state"],"changed")
                self.assertEqual(look(True)["found"],digest(GOOD[::-1]))
                self.assertEqual(look(True)["lines"],["Подписи Authenticode нет."] if key=="nr" else [])

    def test_a_truncated_file_is_refused_and_nothing_changes(self):
        with tempfile.TemporaryDirectory() as tmp, pinned("nr",GOOD):
            root=package(tmp)
            (root/"dlss").mkdir()
            (root/"dlss/nvngx_dlssnr.dll").write_bytes(b"what was there")
            before=tree(root.parent)
            short=Path(tmp)/"nvngx_dlssnr.dll.part"                         # a download that was interrupted
            short.write_bytes(GOOD[:-9])
            with self.assertRaises(c.Error) as stopped:
                c.bring(launcher(root,pick=short),{"id":"nr"})
            for words in (c.spaced(len(GOOD)-9),c.spaced(len(GOOD)),"неполный"):
                self.assertIn(words,stopped.exception.message)
            self.assertEqual((tree(root.parent),staged(root)),(before,[]))
            # The copy itself cut short: what is checked is the staged file, which is the one that would be installed.
            whole=Path(tmp)/"nvngx_dlssnr.dll"
            whole.write_bytes(GOOD)
            with mock.patch.object(c.shutil,"copyfile",lambda source,out: Path(out).write_bytes(GOOD[:100])):
                with self.assertRaises(c.Error) as stopped:
                    c.bring(launcher(root,pick=whole),{"id":"nr"})
            self.assertIn(digest(GOOD[:100])[:16],stopped.exception.message)
            self.assertEqual((tree(root.parent),staged(root)),(before,[]))
        with tempfile.TemporaryDirectory() as tmp, pinned("nr-compat",GOOD):
            root=package(tmp)                                               # no size is pinned for openNR: its hash
            short=Path(tmp)/"nvngx_dlssnr.dll"
            short.write_bytes(GOOD[:-9])
            with self.assertRaises(c.Error) as stopped:
                c.bring(launcher(root,pick=short),{"id":"nr-compat"})
            self.assertIn(digest(GOOD[:-9])[:16],stopped.exception.message)
            self.assertEqual((tree(root.parent),staged(root)),({},[]))

    def test_another_hash_is_refused_with_the_expected_and_the_found_one(self):
        other=GOOD[::-1]                                                    # the same size, other bytes
        for key in c.of("neural-rendering"):
            with self.subTest(key), tempfile.TemporaryDirectory() as tmp, pinned(key,GOOD):
                root=package(tmp)
                source=Path(tmp)/"nvngx_dlssnr.dll"
                source.write_bytes(other)
                with self.assertRaises(c.Error) as stopped:
                    c.bring(launcher(root,pick=source),{"id":key})
                self.assertEqual(stopped.exception.status,400)
                text=stopped.exception.message
                self.assertIn("отклонён",text)
                self.assertIn(digest(other)[:16],text)                      # what was found
                self.assertIn(digest(GOOD)[:16],text)                       # what is expected
                self.assertIn(c.IMPORTS[key]["title"],text)
                self.assertEqual((tree(root.parent),staged(root)),({},[]))
                self.assertFalse(c.LOCK.locked())
        # NVIDIA's original picked for the openNR row (an RTX 20/30/40 owner has it: openNR is built from it): the
        # refusal says which file that is.
        with tempfile.TemporaryDirectory() as tmp, pinned("nr",GOOD), pinned("nr-compat",other):
            root=package(tmp)
            source=Path(tmp)/"nvngx_dlssnr.dll"
            source.write_bytes(GOOD)
            with self.assertRaises(c.Error) as stopped:
                c.bring(launcher(root,pick=source),{"id":"nr-compat"})
            self.assertIn("Это «"+c.IMPORTS["nr"]["title"]+"»",stopped.exception.message)
            self.assertIn("в своей строке",stopped.exception.message)
            self.assertEqual((tree(root.parent),staged(root)),({},[]))

    def test_a_reinstall_over_an_existing_install(self):
        with tempfile.TemporaryDirectory() as tmp, pinned("nr-compat",GOOD):
            root=package(tmp)
            source=Path(tmp)/"nvngx_dlssnr.dll"
            source.write_bytes(GOOD)
            ctx=launcher(root,pick=source)
            c.bring(ctx,{"id":"nr-compat"})
            target=root/"dlss-nr-compat/nvngx_dlssnr.dll"
            stamp=target.stat().st_mtime_ns
            c.bring(ctx,{"id":"nr-compat"})                                 # the same file again: left as it is
            self.assertEqual((target.read_bytes(),target.stat().st_mtime_ns),(GOOD,stamp))
            self.assertFalse((root.parent/"backup").exists())
            target.write_bytes(b"another build")                            # something else stands there
            answer=c.bring(ctx,{"id":"nr-compat"})
            self.assertEqual(target.read_bytes(),GOOD)
            self.assertEqual({f["id"]:f["state"] for f in answer["neural"]["files"]}["nr-compat"],"ok")
            kept=list((root.parent/"backup").glob("components-*/dlss-nr-compat/nvngx_dlssnr.dll"))
            self.assertEqual([p.read_bytes() for p in kept],[b"another build"])     # replaced with a backup
            self.assertEqual(staged(root),[])

    def test_an_unwritable_target_folder_leaves_nothing_half_done(self):
        with tempfile.TemporaryDirectory() as tmp, pinned("nr-compat",GOOD):
            root=package(tmp)
            source=Path(tmp)/"nvngx_dlssnr.dll"
            source.write_bytes(GOOD)
            (root/"dlss-nr-compat").write_bytes(b"a file where the folder must be")
            with self.assertRaises(c.Error) as stopped:
                c.bring(launcher(root,pick=source),{"id":"nr-compat"})
            self.assertIn("Не удалось установить файлы",stopped.exception.message)
            self.assertEqual(tree(root),{"dlss-nr-compat":b"a file where the folder must be"})
            self.assertEqual((staged(root),(root.parent/"backup").exists(),c.LOCK.locked()),([],False,False))
        with tempfile.TemporaryDirectory() as tmp, pinned("nr",GOOD):
            root=package(tmp)
            source=Path(tmp)/"nvngx_dlssnr.dll"
            source.write_bytes(GOOD)
            target=root/"dlss/nvngx_dlssnr.dll"
            target.parent.mkdir()
            target.write_bytes(b"what was there")
            # The folder refuses the write. On Windows for real: a program holds the library open, as a running game
            # does. Elsewhere the system's refusal is made up.
            busy=target.open("rb") if os.name=="nt" else mock.patch.object(
                c.os,"replace",side_effect=PermissionError(13,"Permission denied"))
            with busy, self.assertRaises(c.Error) as stopped:
                c.bring(launcher(root,pick=source),{"id":"nr"})
            self.assertIn("Не удалось установить файлы",stopped.exception.message)
            self.assertEqual(tree(root),{"dlss/nvngx_dlssnr.dll":b"what was there"})
            self.assertEqual((staged(root),c.LOCK.locked()),([],False))
            c.bring(launcher(root,pick=source),{"id":"nr"})                 # once it lets go, the import goes through
            self.assertEqual(target.read_bytes(),GOOD)

    def test_what_a_power_cut_left_in_the_staging_folder_goes_with_the_next_import(self):
        with tempfile.TemporaryDirectory() as tmp, pinned("nr",GOOD):
            root=package(tmp)
            source=Path(tmp)/"nvngx_dlssnr.dll"
            source.write_bytes(GOOD)

            def cut_short():
                stale=root.parent/".ve-stage-cut1"                          # an import the power cut ended
                stale.mkdir()
                (stale/"nvngx_dlssnr.dll").write_bytes(GOOD[:50])
            (root.parent/".ve-runtime-stage-x").mkdir()                     # another module's folder: not ours
            cut_short()
            with self.assertRaises(c.Error):
                c.bring(launcher(root,pick=source,can_run=False),{"id":"nr"})    # a preview removes nothing
            self.assertEqual(staged(root),[".ve-stage-cut1"])
            with self.assertRaises(c.Error):
                c.bring(launcher(root,pick=Path(tmp)/"absent.dll"),{"id":"nr"})  # a refused import cleans too
            self.assertEqual(staged(root),[])
            cut_short()
            c.bring(launcher(root,pick=source),{"id":"nr"})
            self.assertEqual((staged(root),tree(root)),([],{"dlss/nvngx_dlssnr.dll":GOOD}))
            self.assertTrue((root.parent/".ve-runtime-stage-x").is_dir())
        with tempfile.TemporaryDirectory() as tmp, demo():                  # the downloads use the same folder
            root=package(tmp)
            (root.parent/".ve-stage-cut2").mkdir()
            with download({"https://example.invalid/demo.dll":GOOD}):
                c.install(launcher(root),{"id":"demo"})
            self.assertEqual((staged(root),tree(root)),([],{"demo/demo.dll":GOOD}))

    def test_a_link_in_the_files_place_is_said_and_never_followed(self):
        def look(ctx):
            card=c.experimental(ctx,True)["neural"]
            library=next(f for f in card["checks"] if f["id"]=="library")
            self.assertEqual({f["id"]:f["state"] for f in card["files"]}["nr"],"link")
            self.assertEqual((library["state"],card["ready"]),("warn",False))
            self.assertIn("ссылка",library["text"])
        with tempfile.TemporaryDirectory() as tmp, pinned("nr",GOOD):
            # `within` refuses the place (made up here, so that this runs on every PC): the cards say so, no error.
            root=package(tmp)
            ctx=launcher(root,pc("rtx50","nvml","blackwell"))
            real=c.within

            def refusing(folder, child):
                if str(child).endswith("nvngx_dlssnr.dll"):
                    raise c.Error("Путь выходит за пределы выбранной папки.")
                return real(folder,child)
            with mock.patch.object(c,"within",refusing):
                look(ctx)
        made=[]
        for kind in ("a link to the file","a junction for its folder"):
            with tempfile.TemporaryDirectory() as tmp, pinned("nr",GOOD):
                # For real where this account may: the pinned bytes stand in another folder, the runtime has a link.
                root=package(tmp)
                elsewhere=Path(tmp).resolve()/"another install/nvngx_dlssnr.dll"
                elsewhere.parent.mkdir()
                elsewhere.write_bytes(GOOD)
                try:
                    if kind=="a link to the file":
                        (root/"dlss").mkdir()
                        os.symlink(elsewhere,root/"dlss/nvngx_dlssnr.dll")
                    else:
                        import _winapi
                        _winapi.CreateJunction(str(elsewhere.parent),str(root/"dlss"))
                except (OSError,ImportError,AttributeError):               # no right to make links, or not Windows
                    continue
                made.append(kind)
                ctx=launcher(root,pc("rtx50","nvml","blackwell"),pick=elsewhere)
                look(ctx)
                for act,body in ((c.bring,{"id":"nr"}),(c.remove,{"id":"nr","confirm":True})):
                    with self.assertRaises(c.Error):
                        act(ctx,body)
                self.assertEqual((elsewhere.read_bytes(),staged(root),c.LOCK.locked()),(GOOD,[],False))   # untouched
                if kind=="a junction for its folder":
                    os.rmdir(root/"dlss")                                   # the junction itself, not what it names
        if os.name=="nt":
            self.assertIn("a junction for its folder",made)                 # Windows makes one without any right

    def test_remove_needs_the_confirmation_and_keeps_the_file_in_the_backup(self):
        with tempfile.TemporaryDirectory() as tmp, pinned("nr",GOOD):
            root=package(tmp)
            source=Path(tmp)/"nvngx_dlssnr.dll"
            source.write_bytes(GOOD)
            ctx=launcher(root,pc(),pick=source)
            c.bring(ctx,{"id":"nr"})
            target=root/"dlss/nvngx_dlssnr.dll"
            (root/"dlss/nvngx_dlss.dll").write_bytes(b"its neighbour")
            for body in ({"id":"nr"},{"id":"nr","confirm":False},{"id":"nr","confirm":"true"},{"id":"nr","confirm":1}):
                with self.assertRaises(c.Error) as stopped:
                    c.remove(ctx,body)
                self.assertEqual(stopped.exception.status,400)
            self.assertEqual(target.read_bytes(),GOOD)
            answer=c.remove(ctx,{"id":"nr","confirm":True})
            moved=Path(answer["moved_to"])
            self.assertEqual((answer["removed"],target.exists(),moved.read_bytes()),("nr",False,GOOD))   # not erased
            self.assertTrue(moved.is_relative_to(root.parent/"backup"))
            self.assertEqual(tree(root),{"dlss/nvngx_dlss.dll":b"its neighbour"})
            self.assertEqual({f["id"]:f["state"] for f in answer["neural"]["files"]}["nr"],"missing")
            with self.assertRaises(c.Error) as stopped:
                c.remove(ctx,{"id":"nr","confirm":True})
            self.assertEqual(stopped.exception.status,404)

    def test_nothing_is_touched_in_preview_or_while_the_game_runs(self):
        def running(what):
            raise c.Error("Игра запущена.",status=409)
        with tempfile.TemporaryDirectory() as tmp, pinned("nr",GOOD):
            root=package(tmp)
            source=Path(tmp)/"nvngx_dlssnr.dll"
            source.write_bytes(GOOD)
            (root/"dlss").mkdir()
            (root/"dlss/nvngx_dlssnr.dll").write_bytes(b"what was there")
            before=tree(root.parent)
            for change in ({"can_run":False},{"isolated":True},{"require_no_game":running},
                           {"jobs":SimpleNamespace(running=lambda: True)},{"update_pending":True}):
                ctx=launcher(root,pick=source,**change)
                for act,body in ((c.bring,{"id":"nr"}),(c.remove,{"id":"nr","confirm":True})):
                    with self.subTest(change=list(change),act=act.__name__), self.assertRaises(c.Error) as stopped:
                        act(ctx,body)
                    self.assertIn(stopped.exception.status,(400,409))
                self.assertEqual((ctx.asked,c.LOCK.locked()),([],False))     # the file dialog never opened
            for act in (c.bring,c.remove):
                with self.assertRaises(c.Error) as stopped:
                    act(launcher(root,pick=source),{"id":"dlss","confirm":True})    # a download is no import
                self.assertEqual(stopped.exception.status,404)
            nowhere=launcher(None,pick=source)                              # the active runtime is no Cognac package
            for act in (c.bring,c.remove):
                with self.assertRaises(c.Error):
                    act(nowhere,{"id":"nr","confirm":True})
            self.assertEqual(c.experimental(nowhere)["root"],"")
            self.assertEqual({f["state"] for f in c.experimental(nowhere)["neural"]["files"]},{"unknown"})
            closed=launcher(root)                                           # the dialog was closed without a file
            self.assertTrue(c.bring(closed,{"id":"nr"})["cancelled"])
            self.assertEqual((tree(root.parent),staged(root)),(before,[]))


class Warp(unittest.TestCase):
    """nvngx_latewarp.dll, the library of Reflex 2 Frame Warp: no hash of it is known, so it is taken by its
    Authenticode signature. The files are made up, and so is what Windows says of each (trust())."""

    def setUp(self):
        self.enterContext(trust())
        self.tmp=self.enterContext(tempfile.TemporaryDirectory())
        self.root=package(self.tmp)
        self.target=self.root/"dlss/nvngx_latewarp.dll"

    def pick(self, data, name="nvngx_latewarp.dll"):
        """A launcher whose file dialog answers a file of these bytes under that name."""
        folder=Path(self.tmp)/"from a game"
        folder.mkdir(exist_ok=True)
        (folder/name).write_bytes(data)
        return launcher(self.root,pc(),pick=folder/name)

    def record(self):
        path=self.root.parent/"backup/components-imports.json"
        return json.loads(path.read_text(encoding="utf8")) if path.is_file() else {}

    def test_it_is_taken_by_the_signature_of_nvidia(self):
        answer=c.bring(self.pick(WARP),{"id":"latewarp"})
        self.assertEqual((answer["imported"],self.target.read_bytes(),staged(self.root)),("latewarp",WARP,[]))
        kept=self.record()["latewarp"]                                      # what "Проверить" compares with later
        self.assertEqual((kept["sha"],kept["size"],kept["signer"],kept["picked"]),
                         (digest(WARP),len(WARP),NVIDIA,"nvngx_latewarp.dll"))
        self.assertIn("ProductName: NVIDIA Reflex Latewarp",kept["said"])
        card=answer["frame_warp"]
        row=card["files"][0]
        self.assertEqual((row["state"],row["found"],row["why"]),("ok",digest(WARP),None))
        for words in ("Подпись NVIDIA действительна (NVIDIA Corporation)","Не менялся с импорта","SHA-256 тот же",
                      "Ресурс версии: ProductName: NVIDIA Reflex Latewarp"):
            self.assertIn(words," ".join(row["lines"]))
        self.assertEqual((card["ready"],card["state_text"],card["checks"][2]["state"]),(True,"Можно включить","ok"))
        self.assertIn("Найдена в сборке: bin\\dlss\\nvngx_latewarp.dll",card["checks"][2]["text"])
        self.assertIn("рантайм возьмёт её сам",card["checks"][2]["text"])
        self.assertEqual((row["named"],"подтвердить не может" in card["checks"][2]["text"]),(True,False))
        # The version resource need not name it: NVIDIA's own libraries carry a changelist number there. Such a file
        # is taken, and the card says what it cannot confirm.
        answer=c.bring(self.pick(BARE),{"id":"latewarp"})
        self.assertEqual(self.target.read_bytes(),BARE)
        self.assertIn("OriginalFilename: CL 40000002",self.record()["latewarp"]["said"])
        card=answer["frame_warp"]
        self.assertEqual((card["files"][0]["state"],card["files"][0]["named"],card["checks"][2]["state"],card["ready"]),
                         ("ok",False,"note",True))                          # found and usable, but not called fitting
        for words in ("нет слов Frame Warp, latewarp или Reflex","лаунчер подтвердить не может","принята по подписи"):
            self.assertIn(words,card["checks"][2]["text"])
        # So is any other 64-bit library NVIDIA signed that is none of the named ones (the rule as it was decided:
        # refused are only the signature, the machine type and a name of another library). What it calls itself is
        # shown in its row, and kept.
        answer=c.bring(self.pick(NVML),{"id":"latewarp"})
        row=answer["frame_warp"]["files"][0]
        self.assertEqual((row["state"],row["named"]),("ok",False))
        self.assertIn("Ресурс версии: ProductName: NVIDIA Management Library 610.88",row["lines"][1])
        self.assertIn("лаунчер подтвердить не может",answer["frame_warp"]["checks"][2]["text"])
        self.assertEqual(answer["frame_warp"]["checks"][2]["state"],"note")
        self.assertIn("файл с подписью NVIDIA на месте: Frame Warp можно включить, хотя",answer["frame_warp"]["enable"])
        self.assertNotIn("библиотека на месте",answer["frame_warp"]["enable"])
        self.assertIn("NVIDIA Management Library",self.record()["latewarp"]["said"])
        # (its own file name, in whatever case, is no other library's)
        called=Path(self.tmp)/"called.dll"
        called.write_bytes(CALLED)
        self.assertIsNone(c.judged(c.IMPORTS["latewarp"],called)[0])
        c.bring(self.pick(BARE),{"id":"latewarp"})
        kept=sorted(p.read_bytes() for p in (self.root.parent/"backup").glob("components-*/dlss/nvngx_latewarp.dll"))
        self.assertEqual(kept,sorted([WARP,BARE,NVML]))                      # each replaced with a backup
        # A name of its own that is no other nvngx name does not refuse it.
        c.bring(self.pick(WARP,"latewarp from the game.dll"),{"id":"latewarp"})
        self.assertEqual((self.target.read_bytes(),self.record()["latewarp"]["picked"]),(WARP,"latewarp from the game.dll"))

    def test_everything_else_is_refused_with_the_reason(self):
        self.target.parent.mkdir()
        self.target.write_bytes(b"what was there")
        before=tree(self.root.parent)
        for data,name,words in (
                (PLAIN,"nvngx_latewarp.dll","подписи Authenticode нет"),
                (BROKEN,"nvngx_latewarp.dll","файл изменён после подписания"),
                (ALIEN,"nvngx_latewarp.dll","файл подписал «Somebody Else Ltd», а нужна подпись «NVIDIA Corporation»"),
                (X86,"nvngx_latewarp.dll","это не 64-разрядная библиотека DLL (x86, DLL)"),
                (TOOL,"nvngx_latewarp.dll","это не 64-разрядная библиотека DLL (x64, EXE)"),
                (b"only text","nvngx_latewarp.dll","это не 64-разрядная библиотека DLL (не программа Windows)"),
                (DLSS,"nvngx_latewarp.dll","это другая библиотека NVIDIA (ProductName: NVIDIA Deep Learning SuperSampling"),
                (STREAM,"nvngx_latewarp.dll","это другая библиотека NVIDIA (ProductName: NVIDIA STREAMLINE PRODUCTION"),
                (NVAPI,"nvngx_latewarp.dll","это другая библиотека NVIDIA (OriginalFilename: nvapi64.dll"),
                (WARP,"nvngx_dlss.dll","это другая библиотека NVIDIA NGX (nvngx_dlss.dll)"),
                (BARE,"nvngx_dlssg.dll","это другая библиотека NVIDIA NGX (nvngx_dlssg.dll)"),
                (b"","nvngx_latewarp.dll","его размер 0 байт")):
            with self.subTest(words), self.assertRaises(c.Error) as stopped:
                c.bring(self.pick(data,name),{"id":"latewarp"})
            self.assertEqual(stopped.exception.status,400)
            self.assertIn("Файл отклонён",stopped.exception.message)
            self.assertIn(words,stopped.exception.message)
            self.assertEqual((tree(self.root.parent),staged(self.root),c.LOCK.locked()),(before,[],False))
        with mock.patch.dict(c.IMPORTS["latewarp"],limit=100), self.assertRaises(c.Error) as stopped:
            c.bring(self.pick(WARP),{"id":"latewarp"})                      # larger than any such library is
        self.assertIn("это не nvngx_latewarp.dll",stopped.exception.message)
        self.assertEqual((tree(self.root.parent),self.record()),(before,{}))
        # Where Windows cannot be asked (not Windows) nothing is taken: the signature is the only rule there is.
        nowhere=dict(state="unavailable",signer="",detail="подпись Authenticode проверяет только Windows")
        with mock.patch.object(c.authenticode,"signature",lambda path: nowhere), self.assertRaises(c.Error) as stopped:
            c.SIGNED.clear()
            c.bring(self.pick(WARP),{"id":"latewarp"})
        self.assertIn("проверяет только Windows",stopped.exception.message)
        self.assertEqual(tree(self.root.parent),before)

    def test_check_says_whether_it_is_still_the_imported_file(self):
        ctx=self.pick(WARP)
        c.bring(ctx,{"id":"latewarp"})
        look=lambda: c.experimental(ctx,True)["frame_warp"]                 # noqa: E731
        self.assertIn("Не менялся с импорта",look()["files"][0]["lines"][2])
        self.target.write_bytes(BARE)                                       # another file NVIDIA signed, put by hand
        row=look()["files"][0]
        self.assertEqual((row["state"],row["why"]),("ok",None))
        self.assertIn("Изменён после импорта",row["lines"][2])
        self.target.write_bytes(PLAIN)                                      # a file nobody signed
        card=look()
        self.assertEqual((card["files"][0]["state"],card["files"][0]["why"],card["ready"],card["checks"][2]["state"]),
                         ("changed","подписи Authenticode нет",False,"warn"))
        self.assertIn("этот файл рантайму не подойдёт: подписи Authenticode нет",card["checks"][2]["text"])
        self.target.write_bytes(WARP)
        (self.root.parent/"backup/components-imports.json").unlink()        # no word of any import
        row=look()["files"][0]
        self.assertEqual(row["state"],"ok")
        self.assertIn("Записи об импорте нет",row["lines"][2])
        for junk in ("[1, 2]",'{"latewarp": "text"}','{"latewarp": {"sha": 5, "when": "then"}}',"\0\0\0\0","{"):
            (self.root.parent/"backup/components-imports.json").write_text(junk,encoding="utf8")
            row=look()["files"][0]                                          # what a power cut or a hand left there
            self.assertEqual(row["state"],"ok",junk)
            self.assertNotIn("Не менялся с импорта",row["lines"][2],junk)
        c.bring(ctx,{"id":"latewarp"})                                      # the same file again: its record is back
        self.assertEqual(self.record()["latewarp"]["sha"],digest(WARP))
        self.assertRegex(look()["files"][0]["lines"][2],r"^Не менялся с импорта \d\d\.\d\d\.\d{4} \d\d:\d\d: SHA-256 тот же\.$")
        # Remove: only when confirmed; moved into the backup; the record goes with it.
        with self.assertRaises(c.Error) as stopped:
            c.remove(ctx,{"id":"latewarp"})
        self.assertEqual((stopped.exception.status,self.target.read_bytes()),(400,WARP))
        answer=c.remove(ctx,{"id":"latewarp","confirm":True})
        self.assertEqual((self.target.exists(),Path(answer["moved_to"]).read_bytes(),self.record()),(False,WARP,{}))
        self.assertEqual((answer["frame_warp"]["files"][0]["state"],answer["frame_warp"]["ready"]),("missing",False))
        for change in ({"can_run":False},{"isolated":True}):                # a preview takes and removes nothing
            with self.assertRaises(c.Error) as stopped:
                c.bring(launcher(self.root,pc(),pick=Path(self.tmp)/"from a game/nvngx_latewarp.dll",**change),{"id":"latewarp"})
            self.assertEqual((stopped.exception.status,self.target.exists()),(409,False))

    def test_the_other_places_the_runtime_looks_in(self):
        models=Path(self.tmp)/"ProgramData/NVIDIA/NGX/models/latewarp"
        ctx=launcher(self.root,pc())
        with mock.patch.dict(c.IMPORTS["latewarp"],system=str(models)):
            look=lambda: c.experimental(ctx,True)["frame_warp"]             # noqa: E731
            deep=models/"versions/1/files/too deep"
            deep.mkdir(parents=True)
            (deep/"nvngx_latewarp.dll").write_bytes(WARP)                   # four folders down: the runtime stops at three
            self.assertEqual((look()["checks"][2]["state"],c.lurking(models,"nvngx_latewarp.dll")),("warn",None))
            found=deep.parent/"NVNGX_LateWarp.dll"
            found.write_bytes(WARP)                                         # three down, in any case of letters
            card=look()
            self.assertEqual((card["checks"][2]["state"],card["ready"],card["files"][0]["state"]),("ok",True,"missing"))
            self.assertIn(f"Найдена в папке моделей NGX драйвера NVIDIA: {found}. Подпись NVIDIA действительна: рантайм "
                          "возьмёт её сам.",card["checks"][2]["text"])
            # bin\streamline comes before that folder, a file beside the EXE before both, and bin\dlss, which the
            # package's launch script names to the runtime, before everything.
            (self.root/"streamline").mkdir()
            (self.root/"streamline/nvngx_latewarp.dll").write_bytes(BARE)
            self.assertEqual((look()["checks"][2]["state"],look()["ready"]),("note",True))
            text=look()["checks"][2]["text"]
            self.assertIn("Найдена в сборке: bin\\streamline\\nvngx_latewarp.dll.",text)
            self.assertIn("лаунчер подтвердить не может",text)                 # that one says nothing of itself
            self.assertIn("Рантайм берёт первую найденную; есть ещё в папке моделей NGX драйвера NVIDIA: ",text)
            (self.root/"nvngx_latewarp.dll").write_bytes(PLAIN)             # nobody signed the first one it finds
            card=look()
            self.assertEqual((card["checks"][2]["state"],card["ready"],card["state_text"]),("warn",False,"Проверить · 1"))
            self.assertIn("Найдена в сборке: bin\\nvngx_latewarp.dll. Но этот файл рантайму не подойдёт: подписи "
                          "Authenticode нет.",card["checks"][2]["text"])
            self.assertIn("есть ещё в сборке: bin\\streamline\\nvngx_latewarp.dll; в папке моделей NGX",card["checks"][2]["text"])
            self.target.parent.mkdir()
            self.target.write_bytes(WARP)                                   # the imported one comes first
            card=look()
            self.assertEqual((card["checks"][2]["state"],card["ready"],card["state_text"]),("ok",True,"Можно включить"))
            self.assertIn("Найдена в сборке: bin\\dlss\\nvngx_latewarp.dll. Подпись NVIDIA действительна",card["checks"][2]["text"])
            self.assertIn("есть ещё в сборке: bin\\nvngx_latewarp.dll; в сборке: bin\\streamline\\",card["checks"][2]["text"])
            self.assertEqual(found.read_bytes(),WARP)                       # that folder is only read
            self.assertEqual(sorted(p.name for p in models.rglob("*") if p.is_file()),["NVNGX_LateWarp.dll","nvngx_latewarp.dll"])
        self.assertIsNone(c.lurking(Path(self.tmp)/"no such folder","nvngx_latewarp.dll"))


class Signatures(unittest.TestCase):
    """backend/authenticode.py against Windows itself (offline): a program signed by the Python Software Foundation
    (this Python's own, in python.org's builds), a copy of it with one byte changed, a file that is no program, no
    file at all. Elsewhere than on Windows everything is "unavailable"."""

    def setUp(self):
        self.a=c.authenticode
        files=[Path(sys.executable)]+sorted(Path(sys.base_prefix).glob("python*.dll"))
        ours=[p for p in files if p.is_file() and self.a.signature(p)["state"]=="valid"
              and self.a.signature(p)["signer"]=="Python Software Foundation"]
        self.signed=ours[0] if ours else None
        self.library=next((p for p in ours if p.suffix.lower()==".dll"),None)

    def test_a_signed_program_a_changed_copy_no_program_and_no_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            text=Path(tmp)/"notes.dll"
            text.write_bytes(b"not a program at all\n"*50)
            absent=self.a.signature(Path(tmp)/"absent.dll")
            self.assertEqual((absent["state"],absent["signer"],self.a.signature(tmp)["state"]),("unavailable","","unavailable"))
            for answer in (absent,self.a.signature(text),self.a.signature(sys.executable)):
                self.assertEqual(set(answer),{"state","signer","detail"})
                self.assertIn(answer["state"],("valid","unsigned","invalid","unavailable"))
                self.assertTrue(answer["detail"])
            if os.name!="nt":
                self.assertEqual({self.a.signature(p)["state"] for p in (text,sys.executable)},{"unavailable"})
                return
            self.assertEqual((self.a.signature(text)["state"],self.a.signature(text)["signer"]),("unsigned",""))
            if self.signed is None:
                self.skipTest("this Python is not signed by the Python Software Foundation: nothing signed to try")
            found=self.a.signature(self.signed)
            self.assertEqual((found["state"],found["signer"]),("valid","Python Software Foundation"))
            (Path(tmp)/"папка с пробелом").mkdir()                              # a path as a Russian Windows has them
            whole=Path(tmp)/"папка с пробелом"/("копия "+self.signed.name)
            whole.write_bytes(self.signed.read_bytes())
            self.assertEqual(self.a.signature(whole)["state"],"valid")          # the same bytes under another name
            self.assertEqual(self.a.signature(str(whole))["signer"],"Python Software Foundation")
            # A fault inside the Windows call says nothing of the file: "unavailable", never "valid".
            class Faulty:
                def __getattr__(self, name):
                    def call(*args):
                        raise OSError("exception: access violation reading 0x0000000000000000")
                    return call
            with mock.patch.object(self.a,"_api",(Faulty(),self.a._libraries()[1])):
                failed=self.a.signature(whole)
            self.assertEqual((failed["state"],failed["signer"]),("unavailable",""))
            self.assertIn("не ответила",failed["detail"])
            self.assertEqual(self.a.signature(whole)["state"],"valid")          # and the next question is answered
            data=bytearray(self.signed.read_bytes())
            data[len(data)//2]^=0xFF                                            # one byte in the middle
            changed=Path(tmp)/self.signed.name
            changed.write_bytes(data)
            found=self.a.signature(changed)
            self.assertEqual((found["state"],found["signer"]),("invalid","Python Software Foundation"))
            self.assertIn("изменён после подписания",found["detail"])
            if self.library is not None:
                # components.judged with Windows itself, on a real signed DLL (the signer it asks for being this
                # Python's and the file the DLL's own for the test): the DLL as it is passes, a copy with one byte
                # changed does not, and neither does the DLL when another signer is asked for, or another file than
                # the one it calls itself.
                data=bytearray(self.library.read_bytes())
                data[len(data)//2]^=0xFF
                spoiled=Path(tmp)/("changed "+self.library.name)
                spoiled.write_bytes(data)
                c.SIGNED.clear()
                with mock.patch.dict(c.IMPORTS["latewarp"],signer="Python Software Foundation"):
                    self.assertIn("это другая библиотека NVIDIA",c.judged(c.IMPORTS["latewarp"],self.library)[0])
                own=self.a.described(self.library)["names"].get("OriginalFilename") or self.library.name
                with mock.patch.dict(c.IMPORTS["latewarp"],signer="Python Software Foundation",file=own):
                    why,found=c.judged(c.IMPORTS["latewarp"],self.library)
                    self.assertEqual((why,found["signature"]["state"]),(None,"valid"))
                    self.assertIn("изменён после подписания",c.judged(c.IMPORTS["latewarp"],spoiled)[0])
                self.assertIn("а нужна подпись «NVIDIA Corporation»",c.judged(c.IMPORTS["latewarp"],self.library)[0])

    def test_what_kind_of_program_a_file_is(self):
        nothing={"machine":"","dll":None,"names":{}}
        with tempfile.TemporaryDirectory() as tmp:
            text=Path(tmp)/"notes.dll"
            text.write_bytes(b"MZ and nothing more")
            self.assertEqual((self.a.described(text),self.a.described(Path(tmp)/"absent.dll")),(nothing,nothing))
            head=bytearray(0x200)                                               # the headers of a 64-bit DLL, made up
            head[0:2]=b"MZ"
            struct.pack_into("<I",head,0x3C,0x80)
            head[0x80:0x84]=b"PE\0\0"
            struct.pack_into("<H",head,0x84,0x8664)
            struct.pack_into("<H",head,0x96,0x2022)
            made=Path(tmp)/"made-up.dll"
            made.write_bytes(head)
            self.assertEqual(self.a.described(made),{"machine":"x64","dll":True,"names":{}})
            struct.pack_into("<HH",head,0x84,0x014C,0)
            struct.pack_into("<H",head,0x96,0x0102)
            made.write_bytes(head)
            self.assertEqual(self.a.described(made),{"machine":"x86","dll":False,"names":{}})
        if os.name=="nt":
            program=self.a.described(sys.executable)
            self.assertIn(program["machine"],("x64","x86","arm64"))
            self.assertIs(program["dll"],False)
            if self.signed is not None:                                         # python.org's build names its files
                self.assertTrue(self.a.described(self.signed)["names"].get("OriginalFilename"))


class Cards(unittest.TestCase):
    """The two cards of the experimental features, from a made-up answer of hardware.pc."""

    def card(self, facts, root=None, name="neural"):
        return c.experimental(launcher(root,facts))[name]

    def test_the_matrix_marks_unverified_combinations(self):
        card=self.card(pc())
        self.assertEqual([r["id"] for r in card["matrix"]],["rtx50","rtx40","rtx30","rtx20","other"])
        self.assertEqual([r["backend"] for r in card["matrix"]],["nr","nr-compat","nr-compat","nr-compat",None])
        for row in card["matrix"][:4]:
            self.assertEqual((row["state_text"],row["verified"]),("не проверено",False))
        self.assertEqual([r["driver"] for r in card["matrix"][:4]],["610.88 или новее"]*4)
        self.assertEqual([r["first"] for r in card["matrix"]],[None,"nr","nr","nr",None])
        for row in card["matrix"][1:4]:                                     # NVIDIA's signed file first, when imported
            self.assertIn("рантайм сначала пробует его",row["backend_text"])
            self.assertIn(c.IMPORTS["nr"]["title"],row["backend_text"])
        self.assertNotIn("сначала",card["matrix"][0]["backend_text"])
        self.assertEqual((card["matrix"][4]["state_text"],card["matrix"][4]["verified"]),("бэкенда нет",False))
        self.assertIn("bin\\dlss",card["matrix"][0]["backend_text"])
        self.assertIn("bin\\dlss-nr-compat",card["matrix"][2]["backend_text"])
        self.assertIn("нет данных до замера",card["cost"])
        self.assertIn("«Графика»",card["enable"])
        self.assertIn("ничего не включает",card["enable"])
        for text in (card["signature"],card["facts"][1]):                   # said plainly, on the card and in the answer
            self.assertIn("Подпись Authenticode лаунчер проверяет средствами Windows, без сети",text)
            self.assertIn("по размеру и SHA-256",text)
            self.assertIn("openNR не подписана по своей природе",text)
        self.assertEqual([(f["id"],f["path"],f["size"]) for f in card["files"]],
                         [("nr","bin\\dlss\\nvngx_dlssnr.dll",266424944),
                          ("nr-compat","bin\\dlss-nr-compat\\nvngx_dlssnr.dll",None)])      # not the library of Frame Warp
        self.assertIn("266 424 944 байт · SHA-256 "+NVIDIA_SHA.lower(),card["files"][0]["spec"])
        # "проверено" comes from the catalog alone: a combination somebody verified is listed there.
        with mock.patch.dict(c.IMPORTS["nr-compat"],verified=["rtx30"]):
            states={r["id"]:r["state_text"] for r in self.card(pc())["matrix"]}
        self.assertEqual(states,{"rtx50":"не проверено","rtx40":"не проверено","rtx30":"проверено",
                                 "rtx20":"не проверено","other":"бэкенда нет"})

    def test_the_backend_follows_the_architecture_not_the_model_number(self):
        for cls,arch,backend in (("rtx50","blackwell","nr"),("rtx40","ada","nr-compat"),("rtx30","ampere","nr-compat"),
                                 ("rtx20","turing","nr-compat")):
            card=self.card(pc(cls,"nvml",arch))
            self.assertEqual((card["current"],card["backend"]),(cls,backend))
            self.assertEqual([r["id"] for r in card["matrix"] if r["current"]],[cls])
            self.assertEqual([f["id"] for f in card["files"] if f["mine"]],[backend])
            self.assertEqual({f["id"]:f["tag"] for f in card["files"]},
                             {"nr":"Для этой видеокарты","nr-compat":None} if backend=="nr" else
                             {"nr":"Рантайм пробует первым","nr-compat":"Для этой видеокарты"})
            self.assertEqual((card["checks"][0]["id"],card["checks"][0]["state"]),("gpu","ok"))
        # An RTX 5000 Ada is no RTX 50: a class guessed from the model's number chooses no backend (nor does a class
        # said to come from the driver without the architecture it would come from).
        self.assertIsNone(self.card(pc("rtx50","nvml",None))["backend"])
        for cls in ("rtx50","rtx40","rtx"):
            card=self.card(pc(cls,"name",None,model="RTX 5000 Ada Generation"))
            self.assertEqual((card["current"],card["backend"],card["ready"]),(None,None,False))
            self.assertEqual((card["checks"][0]["state"],card["state"]),("warn","warn"))
            self.assertIn("архитектура не прочитана",card["checks"][0]["text"])
            self.assertFalse(any(r["current"] for r in card["matrix"]))
        for cls,vendor,model in (("radeon","amd","Radeon RX 7800 XT"),("arc","intel","Arc A770"),
                                 ("nvidia","nvidia","GTX 1660"),("integrated","intel","Iris Xe")):
            card=self.card(pc(cls,"vendor",None,None,model,vendor))
            self.assertEqual((card["current"],card["backend"],card["state_text"]),("other",None,"Нужна GeForce RTX"))
        # No hardware module, an answer that fails, no adapter: unknown, never an error of the page.
        for facts,words in ((None,"Нет данных"),(RuntimeError("the probe is being rewritten"),"Нет данных"),
                            ({"adapter":None,"runtime":{"active":False},"error":None},"Нет в активном рантайме"),
                            ({"adapter":None,"runtime":{"active":True,"features":["neural-rendering"]},"error":None},
                             "Видеокарта не определена")):
            answer=c.experimental(launcher(None,facts))
            card=answer["neural"]
            self.assertEqual((card["current"],card["backend"],card["ready"]),(None,None,False))
            self.assertEqual((card["state"],card["state_text"]),("note",words))
            self.assertEqual(len(card["matrix"]),5)
            if not isinstance(facts,dict):
                self.assertTrue(answer["pc"]["error"])
                self.assertIn("Нет данных",answer["frame_warp"]["checks"][0]["text"])
                self.assertEqual(answer["frame_warp"]["state_text"],"Нет данных")
        # A card that suits, a runtime without the feature: nothing to fix here, whatever file is missing.
        card=self.card(pc(features=("frame-warp",)))
        self.assertEqual((card["backend"],card["state"],card["state_text"]),("nr-compat","note","Нет в активном рантайме"))
        self.assertIn("RuntimeError",c.experimental(launcher(None,RuntimeError("x")))["pc"]["error"])
        # The real answer always has an "error" key: the hardware probe's own word, not a missing answer. With the
        # probe silent the adapter is known from the registry alone: by its name, so no backend is chosen.
        for features in (None,(),("frame-warp","neural-rendering")):
            facts=dict(pc("rtx30","name",None,features=features),error="the probe did not answer within 25 s")
            answer=c.experimental(launcher(None,facts))
            self.assertIsNone(answer["pc"]["error"])
            self.assertEqual(answer["pc"]["adapter"],"NVIDIA GeForce RTX 3060")
            self.assertNotIn("Нет данных"," ".join(f["text"] for f in answer["frame_warp"]["checks"]+answer["neural"]["checks"]))
            self.assertEqual((answer["neural"]["backend"],answer["neural"]["checks"][0]["state"]),(None,"warn"))
        json.dumps(c.experimental(launcher(None,pc(features=None))))

    def test_what_the_card_needs_on_this_pc(self):
        def state(card, ident):
            return next(f for f in card["checks"] if f["id"]==ident)["state"]
        for driver,expected in (("610.88","ok"),("611.02","ok"),("700.10","ok"),("610.87","warn"),("566.03","warn"),
                                (None,"warn"),("32.0.16.1088","warn")):    # Windows' own number is not compared
            self.assertEqual(state(self.card(pc(driver=driver)),"driver"),expected,driver)
        self.assertEqual(state(self.card(pc("rtx50","nvml","blackwell",driver="566.03")),"driver"),"warn")
        self.assertEqual(state(self.card(pc("rtx50","nvml","blackwell")),"driver"),"ok")
        self.assertEqual((c.driver_number("610.88"),c.driver_number(" 566.03 "),c.driver_number("32.0.16.1088"),
                          c.driver_number(None)),((610,88),(566,3),None,None))
        for kind,expected in (("windows","ok"),("wine","warn"),("other","warn")):
            with mock.patch.object(c,"system",lambda: kind):
                self.assertEqual(state(self.card(pc()),"system"),expected)
                self.assertEqual(state(self.card(pc("rtx50","nvml","blackwell")),"system"),expected)
        self.assertIn(c.system(),("windows","wine","other"))
        with tempfile.TemporaryDirectory() as tmp, pinned("nr-compat",GOOD), mock.patch.object(c,"system",lambda: "windows"):
            root=package(tmp)
            log={"when":1797300000.0,"features":{"neural-rendering":"openNR init failed (0xbad0000c). Check driver"}}
            card=self.card(pc(log=log),root)
            self.assertEqual((state(card,"library"),card["ready"],card["state_text"]),("warn",False,"Проверить · 1"))
            self.assertIn("openNR init failed (0xbad0000c). Check driver",card["checks"][-1]["text"])    # as written
            target=root/"dlss-nr-compat/nvngx_dlssnr.dll"
            target.parent.mkdir()
            target.write_bytes(b"another build")
            card=self.card(pc(),root)
            self.assertEqual((state(card,"library"),card["ready"]),("warn",False))
            self.assertIn(digest(b"another build")[:16],next(f for f in card["checks"] if f["id"]=="library")["text"])
            target.write_bytes(GOOD)
            card=self.card(pc(),root)
            self.assertEqual([f["state"] for f in card["checks"]],["ok","ok","ok","ok","ok","note"])
            # Everything this PC needs is there, and still nobody has verified that the combination works.
            self.assertEqual((card["ready"],card["state"],card["state_text"]),(True,"ok","Условия выполнены · не проверено"))
            self.assertEqual(next(r for r in card["matrix"] if r["current"])["state_text"],"не проверено")
            with mock.patch.dict(c.IMPORTS["nr-compat"],verified=["rtx30"]):
                self.assertEqual(self.card(pc(),root)["state_text"],"Условия выполнены · проверено")
            # NVIDIA's signed original beside it: on this card the runtime tries that one first, and the card says so.
            library=lambda: next(f for f in self.card(pc(),root)["checks"] if f["id"]=="library")     # noqa: E731
            self.assertNotIn("сначала пробует",library()["text"])
            with pinned("nr",BARE):
                (root/"dlss").mkdir()
                (root/"dlss/nvngx_dlssnr.dll").write_bytes(BARE)
                self.assertIn("«"+c.IMPORTS["nr"]["title"]+"» импортирован: рантайм сначала пробует его",library()["text"])
                self.assertEqual((library()["state"],self.card(pc(),root)["state_text"]),("ok","Условия выполнены · не проверено"))
            # After a run the runtime's own word counts: "not there", its words for a thing it could not use.
            refused={"when":1797300000.0,"features":{"neural-rendering":"not there: Update the NVIDIA driver to 610.88 or newer"}}
            card=self.card(pc(log=refused),root)
            self.assertEqual((state(card,"log"),card["ready"],card["state"],card["state_text"]),
                             ("warn",False,"warn","Проверить · 1"))
            self.assertIn("Update the NVIDIA driver to 610.88 or newer",card["checks"][-1]["text"])
            other={"when":1797300000.0,"features":{"neural-rendering":"feature made (experimental)"}}
            self.assertEqual((state(self.card(pc(log=other),root),"log"),self.card(pc(log=other),root)["ready"]),("note",True))
            # The words the runtime's header line begins with: switched off is no refusal, refused is one.
            for line,expected,words in (
                    ("not there: switched off (neural_rendering = off in settings.ini: not asked for)","note","функция была выключена в настройках"),
                    ("not there: refused: asked for, but the NVIDIA NGX core did not start","warn","рантайм её не запустил"),
                    ("available: asked for: the runtime check selected the openNR build","note","всё нужное для неё нашлось"),
                    ("available: working","note","функция работала")):
                card=self.card(pc(log={"when":1797300000.0,"features":{"neural-rendering":line}}),root)
                self.assertEqual((state(card,"log"),card["ready"]),(expected,expected=="note"),line)
                self.assertIn(words,card["checks"][-1]["text"])
                self.assertIn("Строка рантайма: "+line,card["checks"][-1]["text"])     # as written, whatever is said of it
            for change in ({"driver":"566.03"},{"features":("frame-warp",)},{"features":None},{"source":"name"}):
                self.assertFalse(self.card(pc(**change),root)["ready"],change)
            with mock.patch.object(c,"system",lambda: "wine"):
                self.assertFalse(self.card(pc(),root)["ready"])

    def test_the_frame_warp_card_with_and_without_the_declared_feature(self):
        with tempfile.TemporaryDirectory() as tmp, trust():
            root=package(tmp)
            (root/"dlss").mkdir()
            (root/"dlss/nvngx_latewarp.dll").write_bytes(WARP)              # the library is there
            card=self.card(pc(),root,"frame_warp")
            self.assertEqual((card["title"],card["download"],card["declared"],card["ready"],card["state"],card["state_text"]),
                             ("Reflex 2 Frame Warp",True,True,True,"ok","Можно включить"))
            self.assertEqual([(f["id"],f["state"]) for f in card["checks"]],
                             [("runtime","ok"),("gpu","ok"),("library","ok"),("fps","note"),("pairs","note"),("log","note")])
            self.assertIn("«frame-warp»",card["checks"][0]["text"])
            self.assertIn("Видеокарта, рантайм и библиотека на месте: Frame Warp можно включить.",card["enable"])
            self.assertIn("лаунчер заранее не знает",card["enable"])            # no promise that it works here
            for words in ("«Графика»","Экспериментальные функции","Reflex 2 Frame Warp","ничего не включает"):
                self.assertIn(words,card["enable"])                             # where the switch is: not on this card
            facts=" ".join(card["facts"])
            for words in ("nvngx_latewarp.dll (NGX, функция 15)", "Автоустановка", "SHA-256", "подпись NVIDIA"):
                self.assertIn(words,facts)
            self.assertNotIn("реализует её сам",facts)                         # the first brief was wrong about that
            for words in ("VODKA v0.7.4","tomk134/vodka-fw","Build 21","GPL-3.0-or-later"):
                self.assertIn(words,card["credit"])
            for words in ("70 FPS","20–30 FPS","артефакты по краям"):
                self.assertIn(words,card["checks"][3]["text"])
            for words in ("FSR и XeSS Frame Warp приостанавливается","С DLSS Frame Generation он работает экспериментально",
                          "этот её не объявляет","Нужно включённое масштабирование"):
                self.assertIn(words,card["checks"][4]["text"])
            both=self.card(pc(features=("frame-warp","frame-warp-with-dlss-fg")),root,"frame_warp")
            self.assertIn("этот рантайм объявляет такую пару",both["checks"][4]["text"])
            row=card["files"][0]                                                # the file's own row, as on the NR card
            self.assertEqual((row["id"],row["path"],row["state"],row["tag"],row["sha"],row["size"]),
                             ("latewarp","bin\\dlss\\nvngx_latewarp.dll","ok","Для вашей RTX можно установить",None,None))
            self.assertIn("по подписи Authenticode «NVIDIA Corporation»",row["spec"])
            # without the declared feature: the stable runtime, another runtime, no answer at all
            for facts,words,header in ((pc(features=("neural-rendering",)),"Не объявляет функцию «frame-warp»","Нет в активном рантайме"),
                                       (pc(features=()),"Не объявляет функцию «frame-warp»","Нет в активном рантайме"),
                                       (pc(features=None),"Не пакет Cognac","Нет в активном рантайме"),
                                       (None,"Нет данных","Нет данных")):
                card=self.card(facts,root,"frame_warp")
                self.assertEqual((card["declared"],card["ready"],card["state"],card["state_text"]),(False,False,"note",header))
                self.assertIn(words,card["checks"][0]["text"])
                self.assertNotIn("можно включить",card["enable"])
                self.assertIn("«Графика»",card["enable"])
                self.assertTrue(card["download"])
            # declared, but the card is no GeForce RTX; any RTX generation will do, however it was told
            card=self.card(pc("radeon","vendor",None,None,"Radeon RX 7800 XT","amd"),root,"frame_warp")
            self.assertEqual((card["declared"],card["ready"],card["state_text"],card["files"][0]["tag"]),
                             (True,False,"Нужна GeForce RTX",None))
            self.assertEqual(self.card(pc("radeon","vendor",None,None,"Radeon RX 7800 XT","amd",features=()),root,
                                       "frame_warp")["state_text"],"Нужна GeForce RTX")         # the card comes first
            card=self.card(pc("unknown","none",None,None,"Display Adapter X1","other"),root,"frame_warp")
            self.assertEqual((card["ready"],card["state_text"],card["checks"][1]["state"]),(False,"Видеокарта не определена","note"))
            self.assertIn("не распознана",card["checks"][1]["text"])               # not called "not a GeForce RTX"
            for cls,source in (("rtx20","nvml"),("rtx50","nvml"),("rtx","name"),("rtx40","name")):
                self.assertTrue(self.card(pc(cls,source),root,"frame_warp")["ready"])
            # the runtime's own line of its last run, and made-up hardware said as such
            log={"when":1797300000.0,"features":{"frame-warp":"NVIDIA Reflex 2 NGX backend initialized"}}
            answer=c.experimental(launcher(root,pc(log=log,fixture={"name":"rtx3060","title":"RTX 3060 12 ГБ"})))
            self.assertIn("NVIDIA Reflex 2 NGX backend initialized",answer["frame_warp"]["checks"][5]["text"])
            self.assertEqual((answer["frame_warp"]["checks"][5]["state"],answer["frame_warp"]["ready"]),("note",True))
            refused={"when":1797300000.0,"features":{"frame-warp":"not there: nvngx_latewarp.dll"}}
            card=self.card(pc(log=refused),root,"frame_warp")
            self.assertEqual((card["checks"][5]["state"],card["ready"],card["state"],card["state_text"]),
                             ("warn",False,"warn","Проверить · 1"))
            self.assertNotIn("можно включить",card["enable"])
            self.assertEqual(self.card(pc(features=(),log=refused),root,"frame_warp")["state"],"note")    # not declared at all
            # The runtime's header line as it writes it today: a feature that was not asked for is no refusal.
            for line,expected,header in (
                    ("not there: switched off (frame_warp = off in settings.ini: not asked for); NVIDIA's "
                     "nvngx_latewarp.dll is in place at D:\\pkg\\bin\\dlss\\nvngx_latewarp.dll","note","Можно включить"),
                    ("not there: switched off by safe mode (COGNAC_SAFE_MODE=1)","note","Можно включить"),
                    ("not there: refused: asked for, but NVIDIA's nvngx_latewarp.dll was not found (looked in "
                     "D:\\pkg\\bin\\dlss); it is not part of this package","warn","Проверить · 1"),
                    ("available: asked for: NVIDIA's nvngx_latewarp.dll is at D:\\pkg\\bin\\dlss\\nvngx_latewarp.dll","note",
                     "Можно включить")):
                card=self.card(pc(log={"when":1797300000.0,"features":{"frame-warp":line}}),root,"frame_warp")
                self.assertEqual((card["checks"][5]["state"],card["state_text"]),(expected,header),line)
                self.assertIn("Строка рантайма: "+line,card["checks"][5]["text"])
            self.assertIn("тестовые данные",answer["pc"]["fixture"])
            self.assertIn("RTX 3060 12 ГБ",answer["pc"]["fixture"])
            self.assertIsNone(c.experimental(launcher(root,pc()))["pc"]["fixture"])
            self.assertIn("ничего не написал",self.card(pc(log={"when":None,"features":{}}),root,"frame_warp")["checks"][5]["text"])
        with tempfile.TemporaryDirectory() as tmp, trust():
            # Declared and an RTX card, but no library anywhere: that is to be fixed. In the stable runtime it is not.
            root=package(tmp)
            card=self.card(pc(),root,"frame_warp")
            self.assertEqual((card["ready"],card["state"],card["state_text"],card["checks"][2]["state"],card["files"][0]["state"]),
                             (False,"warn","Проверить · 1","warn","missing"))
            self.assertIn("Установить и включить",card["checks"][2]["text"])
            self.assertNotIn("можно включить",card["enable"])
            card=self.card(pc(features=()),root,"frame_warp")
            self.assertEqual((card["state"],card["state_text"],card["checks"][2]["state"]),("note","Нет в активном рантайме","note"))
        card=self.card(pc(),None,"frame_warp")                                  # no Cognac package: nothing can be said
        self.assertEqual((card["ready"],card["state"],card["state_text"],card["files"][0]["state"]),
                         (False,"note","Сборка не выбрана","unknown"))
        self.assertIn("Сборка Cognac не выбрана",card["checks"][2]["text"])

    def test_the_routes_of_the_cards(self):
        with tempfile.TemporaryDirectory() as tmp:
            table=c.routes(launcher(package(tmp),pc()))
            self.assertLessEqual({("GET","/api/components/experimental"),("POST","/api/components/import"),
                                  ("POST","/api/components/remove")},set(table))
            for query in ({},{"refresh":"1"}):
                answer=table["GET","/api/components/experimental"](query)
                self.assertEqual(set(answer),{"root","pc","frame_warp","neural"})
                json.dumps(answer)                                          # the envelope's JSON
            with self.assertRaises(c.Error) as stopped:
                table["POST","/api/components/remove"]({"id":"nr"})         # not confirmed
            self.assertEqual(stopped.exception.status,400)
            with self.assertRaises(c.Error) as stopped:
                table["POST","/api/components/import"]({"id":"nosuch"})
            self.assertEqual(stopped.exception.status,404)


class ModelDownloads(unittest.TestCase):
    def test_packages_have_independent_pins_and_fixed_sources(self):
        self.assertEqual(set(c.MODEL_PACKAGES), set(c.IMPORTS))
        for k in c.MODEL_PACKAGES:
            spec = c.model_spec(k)
            self.assertTrue(spec["url"].startswith("https://github.com/"))
            self.assertRegex(spec["id"], "^[a-f0-9]{64}$")
            self.assertNotEqual(spec["id"], c.IMPORTS[k]["sha"])
            self.assertGreater(spec["size"], 0)

    def test_automatic_archive_verifies_outer_and_inner_file_without_a_picker(self):
        with tempfile.TemporaryDirectory() as tmp, pinned("nr-compat", GOOD):
            root = package(Path(tmp)/"city")
            dest = root / "dlss-nr-compat/nvngx_dlssnr.dll"
            cache = Path(tmp)/"test.pkg"
            queue = SimpleNamespace(add=lambda spec, priority: spec, wait=lambda job,progress=None:cache)
            ctx = launcher(root, transfers=queue)
            entry = c.MODEL_PACKAGES["nr-compat"]
            with mock.patch.object(c, "model_sources",return_value=[]), mock.patch.dict(entry, unpacked=len(GOOD)):
                for mode in ("corrupt", "wrong_file", "wrong_model", "valid"):
                    with zipfile.ZipFile(cache,"w") as z:
                        z.writestr("../other.dll" if mode=="wrong_file" else dest.name,
                                   b"x"*len(GOOD) if mode=="wrong_model" else GOOD)
                    entry.update(digest="0"*64 if mode=="corrupt" else c.sha(cache), size=cache.stat().st_size)
                    with c.staging(root) as folder:
                        if mode=="valid":
                            self.assertTrue(c.install_model(ctx,root,"nr-compat",Path(folder)))
                            self.assertEqual(dest.read_bytes(),GOOD)
                        else:
                            with self.assertRaises(c.Error):
                                c.install_model(ctx,root,"nr-compat",Path(folder))
                            self.assertFalse(dest.exists())
                self.assertFalse(ctx.asked)
                self.assertEqual(staged(root),[])

    def test_auto_setup_never_replaces_a_changed_model_without_consent(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=package(Path(tmp)/"city")
            model=root/"dlss-nr-compat/nvngx_dlssnr.dll"
            model.parent.mkdir()
            model.write_bytes(GOOD)
            with c.staging(root) as folder,self.assertRaises(c.Error):
                c.install_model(launcher(root),root,"nr-compat",Path(folder))
            self.assertEqual(model.read_bytes(),GOOD)

    def test_startup_fetches_only_models_of_enabled_features(self):
        info={"features":["frame-warp","neural-rendering"],"values":{"neural":"1"}}
        cards={"neural":{"backend":"nr-compat"},"frame_warp":{"files":[{"mine":True}]}}
        with mock.patch.object(c,"experimental",return_value=cards):
            self.assertEqual(c.model_plan(None,info,"missing"),["nr-compat"])
            self.assertEqual(c.model_plan(None,info,"all"),["nr-compat","latewarp"])
            cards["neural"]["backend"]="nr"
            self.assertEqual(c.model_plan(None,info,"compatible"),["nr","latewarp"])
            info["values"]={}
            self.assertEqual(c.model_plan(None,info,"missing"),[])

    def test_city_warp_checks_active_bin_exactly_once(self):
        with tempfile.TemporaryDirectory() as tmp, trust():
            root=package(Path(tmp)/"city")
            path=root/"dlss/nvngx_latewarp.dll"
            path.parent.mkdir(exist_ok=True)
            path.write_bytes(WARP)
            system=pc()
            system["runtime"]["features"]=["city-warp-direct","frame-warp"]
            self.assertTrue(c.warp_card(root,system)["ready"])
            (root/"nvngx_latewarp.dll").write_bytes(WARP)
            self.assertFalse(c.warp_card(root,system)["ready"])


if __name__ == "__main__":
    unittest.main()
