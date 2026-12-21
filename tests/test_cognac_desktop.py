"""Desktop regressions, with isolated files and deterministic HTTP test responses."""
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import patch

BACK=Path(__file__).resolve().parents[1]/"launcher/cognac/backend"


def load(name,file):
    spec=importlib.util.spec_from_file_location(name,BACK/file)
    module=importlib.util.module_from_spec(spec)
    sys.modules[name]=module
    spec.loader.exec_module(module)
    return module


if "cognac_common" not in sys.modules:
    load("cognac_common","common.py")
common=sys.modules["cognac_common"]
q=load("desktop_queue","transfers.py")
c=load("desktop_components","components.py")
lab=load("desktop_presentmon","presentmon.py")
DATA=b"opaque package"
SPEC=dict(id=hashlib.sha256(DATA).hexdigest(),title="Package",url="https://example.invalid/test",
          size=len(DATA),limit=256)


class Desktop(unittest.TestCase):
    def setUp(self):
        directory=tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root=Path(directory.name)
        self.files={}
        def update(name,default,fn):
            self.files[name]=fn(self.files.get(name,default))
        self.ctx=SimpleNamespace(settings_dir=str(self.root),isolated=False,can_run=True,
           bus=SimpleNamespace(publish=lambda *a:None), read_json=self.files.get,
           write_json=self.files.__setitem__,update_json=update)

    def queue(self,opener=None):
        queue=q.Queue(self.ctx,[SPEC],count=int(opener is not None),opener=opener)
        def close():
            queue.stop()
            for t in queue.workers:
                t.join(3)
                self.assertFalse(t.is_alive())
        self.addCleanup(close)
        return queue

    def finish(self,queue,row):
        with queue.cv:
            self.assertTrue(queue.cv.wait_for(lambda:row["state"] not in q.ACTIVE,6))
        return queue.wait(row)

    def response(self,content=DATA,start=0):
        response=io.BytesIO(content[start:])
        response.status=206 if start else 200
        response.url=SPEC["url"]
        response.headers={"Content-Range":f"bytes {start}-{len(content)-1}/{len(content)}",
                          "Content-Length":str(len(content)-start)}
        return response

    def test_pause_restart_resume_and_cache(self):
        queue=self.queue()
        row=queue.add(SPEC)
        queue.root.mkdir()
        queue.path(row,True).write_bytes(DATA[:4])
        queue.command({"id":row["id"],"action":"pause"})
        queue.command({"id":row["id"],"action":"priority"})
        queue.command({"action":"rate","rate":1500})
        queue.stop()
        self.assertNotIn("https://",json.dumps(self.files))
        requests=[]
        def opened(req,timeout):
            requests.append(req.get_header("Range"))
            return self.response(start=4)
        second=self.queue(opened)
        item=second.status()["items"][0]
        self.assertEqual((item["state"],item["priority"],second.rate),("paused",1,1500))
        second.command({"id":row["id"],"action":"resume"})
        result=self.finish(second,second.rows[row["id"]])
        self.assertEqual(result.read_bytes(),DATA)
        self.assertEqual(self.finish(second,second.add(SPEC)),result)
        self.assertEqual(requests,["bytes=4-"])

    def test_cancellation_wakes_waiter(self):
        queue=self.queue()
        row=queue.add(SPEC)
        queue.command({"id":row["id"],"action":"cancel"})
        with self.assertRaises(q.Error): queue.wait(row)

    def test_retry_and_range_ignored(self):
        attempts=[0]
        def opened(req,timeout):
            attempts[0]+=1
            if attempts[0]==1: raise IOError("temporary")
            return self.response()
        queue=self.queue(opened)
        queue.root.mkdir()
        queue.path(SPEC,True).write_bytes(b"old")
        self.assertEqual(self.finish(queue,queue.add(SPEC)).read_bytes(),DATA)
        self.assertEqual(attempts[0],2)

    def test_corruption_and_source(self):
        queue=self.queue(lambda *a,**kw:self.response(b"x"*len(DATA)))
        with self.assertRaises(q.Error): queue.add(dict(SPEC,url="http://example.invalid"))
        with self.assertRaises(q.Error): queue.add(dict(SPEC,id="../no"))
        row=queue.add(SPEC)
        with self.assertRaisesRegex(q.Error,"SHA-256"): self.finish(queue,row)
        self.assertFalse(queue.path(row).exists())
        self.assertFalse(queue.path(row,True).exists())

    def test_dependencies(self):
        self.assertEqual(c.resolve(["rr","dlss","sl"]),["agi","dlss","rr","sl"])
        with patch.dict(c.CATALOG,{"agi":{"dependencies":["rr"]}}):
            with self.assertRaises(c.Error): c.resolve(["agi"])
        prefs={"upscaler":"dlss","fg":"off"}
        self.ctx.module=lambda name: SimpleNamespace(cognac_info=lambda ctx:dict(values=prefs))
        self.assertEqual(c.required(self.ctx),["agi","sdl","dlss"])
        prefs.update(fg="2",fg_gen="fsr")
        self.assertIn("fsr",c.required(self.ctx))

    def test_csv_and_export(self):
        csv=self.root/"input.csv"
        csv.write_text("Application,ProcessID,SwapChainAddress,MsBetweenPresents\n"+
            "ignored.exe,2,1,190\n"*1400+"Cognac.exe,6,2,100\n"*10+
            "Cognac.exe,6,1,10\n"*999+"Cognac.exe,6,1,200\n"+"Cognac.exe,6,1,NaN\n")
        self.ctx.pick_file=lambda *a,**kw:str(csv)
        r=lab.import_csv(self.ctx,{"label":"A"})["items"][0]
        self.assertEqual((r["count"],r["streams"],r["hitches"],r["low01"]),(1000,2,1,5))
        self.assertAlmostEqual(r["low1"],1000/29,places=2)
        dest=self.root/"output.json"
        self.ctx.pick_file=lambda *a,**kw:str(dest)
        lab.export_json(self.ctx,{})
        self.assertEqual(json.loads(dest.read_text())["items"],[r])

    def test_interrupted_update_and_conflicting_user_change(self):
        worker=load("desktop_worker","update_worker.py")
        root=self.root.resolve()
        stage=root/"stage"
        backup=root/"backup"/"launcher-1.5.0-20261221-120000"
        stage.mkdir()
        backup.mkdir(parents=True)
        journal=root/worker.JOURNAL
        worker.record(journal,dict(backup=backup.name,pid=0),"x")
        (root/"README.md").write_bytes(b"before")
        (stage/"README.md").write_bytes(b"after")
        (stage/"LICENSE").write_bytes(b"new")
        worker.apply(root,stage,["README.md","LICENSE"],backup,journal)
        (root/"docs").mkdir()
        retired=root/"docs/old.txt"
        retired.write_bytes(b"retired")
        worker.retire(root,{"docs/old.txt":worker.digest(retired)},set(),backup,[],journal)
        (root/"LICENSE").write_bytes(b"manual")
        with patch.object(worker,"process_paths",return_value=[]):
            with self.assertRaises(ValueError): worker.recover(root)
            self.assertEqual((root/"README.md").read_bytes(),b"after")
            self.assertFalse(retired.exists())
            (root/"LICENSE").write_bytes(b"new")
            with journal.open("ab") as f: f.write(b'["torn')
            self.assertEqual(worker.recover(root),3)
        self.assertEqual((root/"README.md").read_bytes(),b"before")
        self.assertEqual(retired.read_bytes(),b"retired")
        self.assertFalse((root/"LICENSE").exists())
        self.assertFalse(journal.exists())

    def test_short_and_unrelated_recordings(self):
        path=self.root/"short.csv"
        path.write_text("Application,CPUFrameTime\nOther.exe,23\n")
        with self.assertRaises(common.ApiError): lab.summarize(path)
        path.write_text("Application,CPUFrameTime\nCognac.exe,25\n")
        self.assertIsNone(lab.summarize(path)["low1"])


if __name__=="__main__":
    unittest.main()
