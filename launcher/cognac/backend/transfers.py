"""Per-launcher, content-addressed download queue. Only the bundled catalogue or a verified
release can supply URLs. Persist identifiers, never executable paths or arbitrary URLs."""
import hashlib
import http.client
import os
from pathlib import Path
import re
import shutil
import sys
import threading
import time
import urllib.request

common = sys.modules["cognac_common"]
Error = common.ApiError
ACTIVE = {"queued", "loading", "paused"}
LIMIT = 400 << 20


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def sources(catalog, keys):
    for key in keys:
        item = catalog[key]
        if item["archive"]:
            arc = item["archive"]
            yield dict(url=arc["url"], id=arc["digest"], title=item["title"], limit=LIMIT, size=0)
        else:
            for f in item["files"]:
                yield dict(url=f["url"], id=f["sha"], title=f["path"], limit=LIMIT, size=f.get("bytes", 0))


def release(asset, limit):
    return dict(id=asset["sha256"], title=asset["name"], url=asset["url"], size=asset["size"], limit=limit)


class Queue:
    def __init__(self, ctx, allowed, count=3, opener=urllib.request.urlopen):
        self.ctx = ctx
        self.root = Path(ctx.settings_dir) / "packages-v2"
        self.cv = threading.Condition()
        self.open = opener
        self.stopping = False
        self.rows, self.specs, self.running = {}, {}, set()
        self.next_byte = 0
        self.rate = 0
        saved = ctx.read_json("downloads", {})
        if not isinstance(saved,dict): saved={}
        if type(saved.get("rate")) is int and 0 <= saved["rate"] <= 102400:
            self.rate = saved["rate"]
        trusted = {a["id"]: a for a in allowed}
        for row in saved.get("items", []) if isinstance(saved.get("items"), list) else []:
            if not isinstance(row, dict) or not isinstance(row.get("id"), str):
                continue
            spec = trusted.get(row["id"])
            if not spec:
                continue
            task = self.add(spec, enqueue=False)
            task["priority"] = int(row.get("priority") == 1)
            state = row.get("state")
            task["state"] = ("queued" if state in ("queued", "loading") else state
                             if state in ("paused", "cancelled", "done", "error") else "cancelled")
            task["error"] = str(row.get("error") or "")[:300]
            task["time"] = row.get("time") if type(row.get("time")) in (float,int) else time.time()
            if task["state"] == "done" and not self.path(task).is_file():
                task["state"] = "cancelled"
            file = self.path(task, task["state"] != "done")
            if file.is_file():
                task["done"] = file.stat().st_size
                if task["state"] == "done": task["total"] = task["done"]
        self.workers = [threading.Thread(target=self.worker, daemon=True, name=f"Cognac transfer {i}")
                        for i in range(count)]
        for worker in self.workers:
            worker.start()

    def path(self, row, partial=False):
        path = self.root / (row["id"] + (".part" if partial else ".pkg"))
        if path.is_symlink() or self.root.resolve().parent != Path(self.ctx.settings_dir).resolve():
            raise Error("Не удалось открыть кэш загрузок.")
        return path

    def save(self):
        self.cv.notify_all()
        try:
            self.ctx.write_json("downloads", self.status())
        except OSError as e:
            self.ctx.bus.publish("transfer", {"kind":"bad","text":f"Очередь не сохранена: {e}"})

    def status(self):
        with self.cv:
            ordered = sorted(self.rows.values(), key=lambda r:(r["state"] not in ACTIVE,-r["priority"],-r["time"]))
            return dict(items=[dict(r) for r in ordered[:80]], rate=self.rate)

    def add(self, spec, priority=0, enqueue=True):
        key = spec["id"]
        if not re.fullmatch("[0-9a-f]{64}", key) or not spec["url"].startswith("https://"):
            raise Error("Неверная запись в каталоге.")
        with self.cv:
            self.specs[key] = spec
            row = self.rows.get(key)
            if row and (row["state"] in ACTIVE or key in self.running):
                if priority > row["priority"]:
                    row["priority"] = priority
                    self.save()
                return row
            row = dict(id=key, title=spec["title"], state="queued", done=0, total=spec["size"],
                       speed=0, eta=None, error="", priority=priority, time=time.time())
            self.rows[key] = row
            if enqueue:
                self.save()
            return row

    def command(self, body):
        with self.cv:
            action = body.get("action")
            if action == "rate":
                self.rate = common.arg_int(body, "rate", lo=0, hi=102400)
                self.next_byte = 0
            else:
                r = self.rows.get(common.arg_str(body, "id", max_len=64))
                if not r: raise Error("Загрузка не найдена.")
                if action == "resume" and r["state"] in ("paused","error","cancelled"):
                    r.update(state="queued", error="", time=time.time())
                elif action == "pause" and r["state"] in ACTIVE:
                    r.update(state="paused", speed=0, eta=None)
                elif action == "cancel" and r["state"] in ACTIVE:
                    r.update(state="cancelled", speed=0, eta=None)
                elif action == "priority" and r["state"] in ACTIVE:
                    r["priority"] = 1-r["priority"]
                else:
                    raise Error("Состояние уже изменилось. Проверьте очередь.")
            self.save()
            return self.status()

    def wait(self, row, dest=None, progress=None):
        while True:
            with self.cv:
                if self.stopping: raise Error("Загрузка прервана при закрытии.")
                if row["state"] == "done": break
                if row["state"] not in ACTIVE:
                    raise Error(row["error"] or "Загрузка отменена.")
                self.cv.wait(.25)
                stats = row["done"], row["total"], row["speed"], row["eta"]
            if progress: progress(*stats)
        if dest:
            shutil.copyfile(self.path(row), dest)
            if digest(dest) != row["id"]:
                raise Error("Кэш изменился. Повторите загрузку.")
        return self.path(row)

    def worker(self):
        while True:
            with self.cv:
                if self.stopping: return
                row = min((r for r in self.rows.values() if r["state"] == "queued" and r["id"] not in self.running),
                          key=lambda r:(-r["priority"],r["time"]), default=None)
                if not row:
                    self.cv.wait()
                    continue
                key = row["id"]
                self.running.add(key)
                row["state"] = "loading"
            error = ""
            try:
                for attempt in range(3):
                    try:
                        self.fetch(row, self.specs[key])
                        break
                    except (OSError, http.client.HTTPException):
                        if attempt == 2: raise
                        with self.cv:
                            if self.stopping or row["state"] != "loading": break
                            self.cv.wait_for(lambda:self.stopping or row["state"]!="loading", 2**attempt)
                            if self.stopping or row["state"]!="loading": break
            except Exception as exc:
                error = str(exc)[:320] or "Ошибка загрузки."
            with self.cv:
                self.running.discard(key)
                if not self.stopping and row["state"] == "loading":
                    row.update(state="error" if error else "done", error=error, speed=0, eta=None, time=time.time())
                    self.ctx.bus.publish("transfer", {"kind":"bad" if error else "ok",
                        "text":row["title"]+" · "+(error or "Файл проверен")})
                self.save()

    def fetch(self, row, spec):
        self.root.mkdir(parents=True, exist_ok=True)
        final, part = self.path(row), self.path(row, True)
        limit = spec["size"] or spec["limit"]
        if final.is_file() and final.stat().st_size <= limit and digest(final) == row["id"]:
            row.update(done=final.stat().st_size,total=final.stat().st_size)
            return
        headers = {"User-Agent":"Cognac/"+common.VERSION, "Accept-Encoding":"identity"}
        offset = part.stat().st_size if part.exists() else 0
        if offset and offset < limit:
            headers["Range"] = f"bytes={offset}-"
        else:
            offset = 0
        req = urllib.request.Request(spec["url"],headers=headers)
        try:
            response = self.open(req, timeout=20)
        except urllib.error.HTTPError as exc:
            if offset and exc.code == 416: part.unlink(missing_ok=True)
            raise
        with response as res:
            if not res.url.startswith("https://"): raise Error("Требуется HTTPS.")
            if res.status == 206:
                match = re.fullmatch(r"bytes (\d+)-(\d+)/(\d+)",res.headers.get("Content-Range",""))
                if not match or int(match[1]) != offset: raise Error("Неверное смещение загрузки.")
                total = int(match[3])
            elif res.status == 200:
                offset = 0
                total = int(res.headers.get("Content-Length") or spec["size"])
            else: raise Error(f"HTTP {res.status}")
            if total > limit or (spec["size"] and total != spec["size"]): raise Error("Неверный размер файла.")
            start = time.monotonic()
            with part.open("ab" if offset else "wb") as out:
                while True:
                    with self.cv:
                        if self.stopping or row["state"] != "loading": return
                    chunk = res.read(65536)
                    if not chunk: break
                    if out.tell()+len(chunk)>limit: raise Error("Превышен размер загрузки.")
                    out.write(chunk)
                    with self.cv:
                        done = out.tell()
                        speed = int((done-offset)/max(.01,time.monotonic()-start))
                        row.update(done=done,total=total,speed=speed,eta=int((total-done)/speed) if speed and total else None)
                        if self.rate:
                            self.next_byte = max(time.monotonic(), self.next_byte)+len(chunk)/(self.rate*1024)
                            self.cv.wait_for(lambda:self.stopping or row["state"]!="loading" or not self.rate,
                                             max(0,self.next_byte-time.monotonic()))
        if total and part.stat().st_size!=total: raise IOError("Соединение прервано.")
        if digest(part)!=row["id"]:
            part.unlink(missing_ok=True)
            raise Error("SHA-256 не совпадает. Установка отменена.")
        os.replace(part,final)
        row.update(done=final.stat().st_size,total=final.stat().st_size)

    def stop(self):
        with self.cv:
            self.stopping = True
            self.save()


def start(ctx):
    if not ctx.can_run or ctx.isolated: return
    c, u = ctx.module("components"), ctx.module("updates")
    allowed = list(sources(c.CATALOG, c.CATALOG)) if c else []
    if c and hasattr(c, "model_spec"):
        allowed.extend(c.model_spec(k) for k in c.MODEL_PACKAGES)
    if u:
        manifest = u.cached_manifest(ctx,u.load_settings(ctx)["channel"]) or {}
        for name,limit in (("launcher",u.LAUNCHER_LIMIT),("runtime",u.RUNTIME_LIMIT)):
            if manifest.get(name): allowed.append(release(manifest[name]["asset"], limit))
    ctx.transfers = Queue(ctx,allowed)
    if hasattr(c, "on_queue_ready"):
        c.on_queue_ready(ctx)


def stop(ctx):
    if hasattr(ctx,"transfers"): ctx.transfers.stop()


def state(ctx):
    return {"active":sum(r["state"] in ACTIVE for r in ctx.transfers.status()["items"])} if hasattr(ctx,"transfers") else {}


def routes(ctx):
    def call(body=None):
        if not hasattr(ctx,"transfers"):
            if body is not None: raise Error("Загрузка недоступна в режиме просмотра.")
            return dict(items=[],rate=0,disabled=True)
        return ctx.transfers.status() if body is None else ctx.transfers.command(body)
    return {("GET","/api/transfers/queue"):lambda q:call(),("POST","/api/transfers/queue"):call}
