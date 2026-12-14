"""VictoriaEngine Windows components and GitHub release channel. All sources are fixed in the package."""
import contextlib
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
import zipfile

common = sys.modules["victora_common"]
Error = common.ApiError
CATALOG = json.loads(Path(__file__).with_name("components.json").read_text(encoding="utf8"))
REPO = "tsyeyeywy-jpg/VictoriaEngine"
LOCK = threading.Lock()
CACHE = {}


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def within(root, child):
    target = root / child
    if not target.resolve().is_relative_to(root.resolve()) or target.is_symlink():
        raise Error("Путь выходит за пределы выбранной папки.")
    return target


def fetch(url, dest, expected, limit=400 << 20):
    with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent":"VictoriaEngine/"+common.VERSION}),
                                timeout=45) as r, dest.open("xb") as out:
        if not r.url.startswith("https://"):
            raise Error("Требуется HTTPS.")
        while chunk := r.read(1 << 20):
            if out.tell()+len(chunk) > limit:
                raise Error("Файл превышает лимит размера.")
            out.write(chunk)
    if sha(dest) != expected:
        raise Error("SHA-256 загруженного файла не совпадает. Установка отменена.")


def base(ctx):
    rec = ctx.module("runtimes").active(ctx)
    if not rec or rec.get("adapter") != "victoria-package":
        return None
    root = Path(rec["path"])
    if rec.get("status") == "unsupported" or not ctx.module("runtimes").VictoriaRuntime().detect(str(root)):
        return None
    return within(root, "bin")


def inspect(base_dir, key):
    item = CATALOG[key]
    missing, changed = [], []
    for f in item["files"]:
        path = within(base_dir, Path(item["folder"])/f["path"])
        if not path.is_file():
            missing.append(f["path"])
        else:
            st = path.stat()
            token = (path, st.st_size, st.st_mtime_ns, st.st_ino)
            value = CACHE.get(token) or sha(path)
            CACHE[token] = value
            if value != f["sha"]:
                changed.append(f["path"])
    return dict(id=key, title=item["title"], description=item["description"], folder=item["folder"],
                optional=item["optional"], missing=missing, changed=changed, ok=not (missing or changed))


def listing(ctx):
    CACHE.clear()
    root = base(ctx)
    return {"root":str(root or ""), "catalog":[{"title":v["title"],"description":v["description"]} for v in CATALOG.values()], "items":[inspect(root, k) for k in CATALOG] if root else []}


def prepare(key, temp, source=None):
    item = CATALOG[key]
    archive = item["archive"]
    files = []
    with contextlib.ExitStack() as stack:
        if archive and not source:
            path = temp/"source.zip"
            fetch(archive["url"], path, archive["digest"])
            z = stack.enter_context(zipfile.ZipFile(path))
        for i, f in enumerate(item["files"]):
            out = temp/str(i)
            if source:
                candidates = [within(source, f[k]) for k in ("path", "member") if k in f]
                chosen = next((p for p in candidates if p.is_file()), None)
                if not chosen or chosen.stat().st_size > 192 << 20:
                    raise Error("Не найден подходящий файл " + f["path"])
                shutil.copyfile(chosen, out)
            elif archive:
                entry = z.getinfo(f["member"])
                if entry.file_size > 192 << 20:
                    raise Error("Превышен размер файла в архиве.")
                with z.open(entry) as reader, out.open("xb") as writer:
                    shutil.copyfileobj(reader, writer)
            else:
                fetch(f["url"], out, f["sha"])
            if sha(out) != f["sha"]:
                raise Error("Ошибка SHA-256 для " + f["path"])
            files.append((Path(item["folder"])/f["path"], out))
    return files


def commit(root, files, backup):
    done = []
    try:
        for rel, src in files:
            target = within(root, rel)
            target.parent.mkdir(parents=True, exist_ok=True)
            saved = None
            if target.exists():
                if sha(target) == sha(src):
                    continue
                saved = backup/rel
                saved.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(target, saved)
            os.replace(src, target)
            done.append((target, saved))
    except Exception:
        for path, saved in reversed(done):
            if saved:
                os.replace(saved, path)
            else:
                path.unlink(missing_ok=True)
        raise
    CACHE.clear()


@contextlib.contextmanager
def operation(ctx):
    if not ctx.can_run or ctx.isolated:
        raise Error("Установка недоступна в режиме просмотра.", status=409)
    if not LOCK.acquire(False):
        raise Error("Уже идёт установка.", status=409)
    try:
        ctx.require_no_game("установить обновления")
        if ctx.jobs.running() or getattr(ctx, "update_pending", False):
            raise Error("Дождитесь завершения операций лаунчера.")
        yield
    except (OSError, ValueError, KeyError, zipfile.BadZipFile) as err:
        raise Error("Не удалось установить файлы. " + str(err)) from None
    finally:
        LOCK.release()


def install(ctx, body):
    key = common.arg_str(body,"id",max_len=16)
    with operation(ctx):
        root = base(ctx)
        if not root or not root.is_dir() or key not in (*CATALOG,"missing"):
            raise Error("Выберите установленную сборку VictoriaEngine.")
        source = None
        if body.get("import"):
            if key == "missing":
                raise Error("Выберите один компонент.")
            folder = ctx.pick_folder("Папка с файлами компонента")
            if not folder:
                return listing(ctx)
            source = Path(folder)
        keys = [key]
        if key == "missing":
            keys = [r["id"] for r in listing(ctx)["items"] if r["missing"] and not r["changed"]]
        with tempfile.TemporaryDirectory(prefix=".ve-stage-", dir=root.parent) as tmp:
            files = []
            for k in keys:
                stage = Path(tmp)/k
                stage.mkdir()
                files.extend(prepare(k, stage, source))
            if not files:
                return listing(ctx)
            ctx.require_no_game("заменить компоненты")
            if base(ctx) != root:
                raise Error("Сборка изменилась. Повторите проверку.")
            lock = within(root.parent,"logs/runtime.lock")
            lock.parent.mkdir(exist_ok=True)
            with lock.open("ab"):
                commit(root, files, within(root.parent, "backup/components-"+str(time.time_ns())))
        return listing(ctx)


def folder(ctx, body):
    root = base(ctx)
    key = body.get("id")
    if not root or (key and key not in CATALOG):
        raise Error("Папка недоступна.")
    return ctx.open_folder(str(within(root, CATALOG[key]["folder"] if key else "")))


def release(data):
    tag = data.get("tag_name","")
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag) or data.get("draft") or data.get("prerelease"):
        raise Error("В GitHub нет подходящего стабильного релиза.")
    result = dict(current=common.VERSION, latest=tag[1:], available=False)
    if tuple(map(int,tag[1:].split("."))) <= tuple(map(int,common.VERSION.split("."))):
        return result
    name = "VictoriaEngine-"+tag[1:]+"-win64-portable.zip"
    url = "https://github.com/"+REPO+"/releases/download/"+tag+"/"+name
    for asset in data.get("assets",[]):
        digest = asset.get("digest") or ""
        if asset.get("name")==name and asset.get("browser_download_url")==url and re.fullmatch(r"sha256:[a-f0-9]{64}",digest):
            return dict(result,available=True,url=url,sha=digest[7:],size=int(asset["size"]))
    raise Error("Не найден архив релиза с контрольной суммой GitHub.")


def check(ctx):
    if not ctx.can_run or ctx.isolated:
        return dict(available=False,current=common.VERSION,preview=True)
    url = "https://api.github.com/repos/"+REPO+"/releases/latest"
    try:
        with urllib.request.urlopen(urllib.request.Request(url,headers={"User-Agent":"VictoriaEngine/"+common.VERSION}),
                                    timeout=10) as r:
            result = release(json.loads(r.read(2 << 20)))
        result["portable"] = (Path(ctx.app_root)/"python/python.exe").is_file() and not (Path(ctx.app_root)/".git").exists()
        return result
    except (OSError, ValueError, KeyError) as e:
        raise Error("GitHub недоступен. " + str(e)) from None


def update(ctx, body):
    with operation(ctx):
        info = check(ctx)
        if not info.get("available") or info.get("latest") != body.get("version") or info.get("sha") != body.get("sha"):
            raise Error("Сведения о релизе изменились. Проверьте обновления ещё раз.")
        if not info["portable"] or not getattr(ctx,"update_exit",None):
            raise Error("Автоустановка доступна в портативном лаунчере.")
        root = Path(ctx.app_root).resolve()
        worker = Path(tempfile.mkdtemp(prefix="VictoriaUpdate-"))
        try:
            fetch(info["url"], worker/"release.zip", info["sha"], 96 << 20)
            shutil.copytree(root/"python",worker/"python",ignore=shutil.ignore_patterns("__pycache__"))
            shutil.copy2(Path(__file__).with_name("update_worker.py"),worker)
            ctx.require_no_game("обновить лаунчер")
            ctx.update_pending = True
            subprocess.Popen([str(worker/"python/python.exe"),"-I",str(worker/"update_worker.py"),
                              str(root), str(os.getpid()), info["sha"], info["latest"]], cwd=worker,
                             creationflags=common.NO_WINDOW,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        except Exception:
            ctx.update_pending = False
            if worker.resolve().parent == Path(tempfile.gettempdir()).resolve() and worker.name.startswith('VictoriaUpdate-'):
                shutil.rmtree(worker,ignore_errors=True)
            raise
        threading.Timer(1.5,ctx.update_exit.set).start()
        return {"restarting":True}


def routes(ctx):
    return {("GET","/api/components/list"):lambda q: listing(ctx),
            ("POST","/api/components/install"):lambda b: install(ctx,b),
            ("POST","/api/components/open"):lambda b: folder(ctx,b),
            ("GET","/api/components/version"):lambda q: check(ctx),
            ("POST","/api/components/update"):lambda b: update(ctx,b)}
