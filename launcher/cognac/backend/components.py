"""Cognac Windows components and GitHub release channel. All sources are fixed in the package."""
import contextlib
import ctypes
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

common = sys.modules["cognac_common"]
Error = common.ApiError
CATALOG = json.loads(Path(__file__).with_name("components.json").read_text(encoding="utf8"))
# Files Cognac may not redistribute (components.json "import-only"): there is no source to download them from, the
# player imports a copy he already has. It is accepted by its pinned SHA-256 (and size) alone; an entry of which no
# hash is known ("accept": "signature") by its Authenticode signature, as Windows judges it (authenticode.py). Not
# downloads.
IMPORTS = CATALOG.pop("import-only")
authenticode = common.load_by_path("cognac_authenticode", str(Path(__file__).with_name("authenticode.py")))
REPO = "tsyeyeywy-jpg/CognacEngine"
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
    with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent":"Cognac/"+common.VERSION}),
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
    if not rec or rec.get("adapter") != "cognac-package":
        return None
    root = Path(rec["path"])
    if rec.get("status") == "unsupported" or not ctx.module("runtimes").CognacRuntime().detect(str(root)):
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


@contextlib.contextmanager
def changing(ctx, root, what="заменить компоненты"):
    """A change of the runtime's bin: not while the game runs, not after the build changed, under the runtime's lock.
    Gives the folder of this change in the runtime's backup, where what it replaces or takes out is kept."""
    ctx.require_no_game(what)
    if base(ctx) != root:
        raise Error("Сборка изменилась. Повторите проверку.")
    lock = within(root.parent,"logs/runtime.lock")
    lock.parent.mkdir(exist_ok=True)
    with lock.open("ab"):
        yield within(root.parent, "backup/components-"+str(time.time_ns()))


def staging(root):
    """A staging folder beside the runtime's bin. What an operation that never ended (a power cut) left there goes
    first: one operation runs at a time (LOCK), and only this module makes folders of that name."""
    for stale in root.parent.glob(".ve-stage-*"):
        shutil.rmtree(stale, ignore_errors=True)
    return tempfile.TemporaryDirectory(prefix=".ve-stage-", dir=root.parent)


def install(ctx, body):
    key = common.arg_str(body,"id",max_len=16)
    with operation(ctx):
        root = base(ctx)
        if not root or not root.is_dir() or key not in (*CATALOG,"missing"):
            raise Error("Выберите установленную сборку Cognac.")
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
        with staging(root) as tmp:
            files = []
            for k in keys:
                stage = Path(tmp)/k
                stage.mkdir()
                files.extend(prepare(k, stage, source))
            if not files:
                return listing(ctx)
            with changing(ctx, root) as backup:
                commit(root, files, backup)
        return listing(ctx)


def folder(ctx, body):
    root = base(ctx)
    key = body.get("id")
    if not root or (key and key not in CATALOG):
        raise Error("Папка недоступна.")
    return ctx.open_folder(str(within(root, CATALOG[key]["folder"] if key else "")))


# ---- The experimental features (backend/features.py "frame-warp", "neural-rendering"): each needs a file Cognac may
# not redistribute, imported from the player's own copy (IMPORTS). Nothing is switched on here.
RTX = ("rtx20", "rtx30", "rtx40", "rtx50")
NR_ROWS = (("rtx50", "GeForce RTX 50"), ("rtx40", "GeForce RTX 40"), ("rtx30", "GeForce RTX 30"),
           ("rtx20", "GeForce RTX 20"), ("other", "Другие видеокарты"))
UNVERIFIED = "не проверено"
SWITCH = ("Включается отдельным переключателем «{0}» на странице «Графика», в группе «Экспериментальные функции». "
          "Эта карточка ничего не включает.")
SIGNATURE = ("Подпись Authenticode лаунчер проверяет средствами Windows, без сети. Оригинал NVIDIA принимается по "
             "размеру и SHA-256, его подпись показана рядом. Сборка openNR не подписана по своей природе и "
             "принимается только по SHA-256.")
UNNAMED = ("В её ресурсе версии нет слов Frame Warp, latewarp или Reflex: что это именно библиотека Frame Warp, лаунчер "
           "подтвердить не может, она принята по подписи.")
NOWHERE = dict(state="unknown", found=None, why=None, named=None, lines=[])     # a file's place when no build is chosen
# The first words of the runtime's own lines "frame warp ..." and "neural ..." (runtime-next larp-gpu cognac.rs): what
# each means, and whether it is a refusal. Any other line is shown as written; "not there" in it is taken as one.
LOG_WORDS = (("not there: switched off", "функция была выключена в настройках", "note"),
             ("not there: refused", "функцию включали, но рантайм её не запустил", "warn"),
             ("available: asked for", "функцию включали, и при запуске всё нужное для неё нашлось", "note"),
             ("available: initialised", "функцию включали, рантайм её создал", "note"),
             ("available: working", "функция работала", "note"))
RECORD = "backup/components-imports.json"       # under the runtime: what was imported for the entries without a pin
SIGNED = {}                                     # a file as it looks -> authenticode.signature of it


def spaced(number):
    return f"{number:,}".replace(",", " ")


def of(feature):
    return {k: v for k, v in IMPORTS.items() if v["feature"] == feature}


def system():
    """windows | wine | other. Neural Rendering needs native Windows; the ntdll of Wine exports wine_get_version."""
    if sys.platform != "win32":
        return "other"
    return "wine" if hasattr(ctypes.WinDLL("ntdll"), "wine_get_version") else "windows"


def driver_number(text):
    """NVIDIA's driver number as a pair, "610.88" -> (610, 88); None for any other text (Windows' 32.0.16.1088)."""
    found = re.fullmatch(r"(\d{3,4})\.(\d{2})", str(text or "").strip())
    return (int(found[1]), int(found[2])) if found else None


def this_pc(ctx):
    """(this PC as backend/hardware.py says it: pc, with the selected adapter, the active runtime and its last log;
    why there is no such answer). Without one the cards say that it is not known: ({}, the reason)."""
    hardware = ctx.module("hardware")
    if hardware is None:
        return {}, "раздел оборудования не загрузился"
    try:
        found = hardware.pc(ctx)
    except Exception as err:   # another module's failure must not take this page with it
        return {}, type(err).__name__+": "+str(err)
    return (found, None) if isinstance(found, dict) else ({}, "раздел оборудования не ответил")


def signed(path, fresh=False):
    """authenticode.signature of a file, kept while the file looks unchanged (Windows hashes all of it: a second for
    254 MB); "Проверить" asks anew."""
    st = path.stat()
    token = (str(path), st.st_size, st.st_mtime_ns, st.st_ino)
    if fresh or token not in SIGNED:
        if len(SIGNED) > 64:
            SIGNED.clear()
        SIGNED[token] = authenticode.signature(path)
    return SIGNED[token]


def signature_line(item, mark):
    """What the row of a file says of its signature when its entry names who signs it."""
    if mark["state"] == "valid" and mark["signer"] == item["signer"]:
        return f"Подпись NVIDIA действительна ({mark['signer']})."
    if mark["state"] == "valid":
        return f"Подпись действительна, но подписал «{mark['signer'] or 'имя не прочитано'}», а не «{item['signer']}»."
    if mark["state"] == "unavailable":
        return "Подпись не проверена: " + mark["detail"] + "."
    return mark["detail"][:1].upper() + mark["detail"][1:] + "."


def judged(item, path, name="", fresh=True):
    """(why `path` is not the file an entry accepted by its signature takes, or None; what was found). The rule: a
    64-bit DLL with a valid embedded signature of the entry's signer that is not ANOTHER library of NVIDIA: one
    picked under another nvngx_*.dll name, or one that says none of the entry's `markers` and whose version resource
    names a product on the entry's list of `others` or calls the file itself by another *.dll name (nvapi64.dll, a
    part of the driver, is signed by NVIDIA as well). What the resource says is told and never required: NVIDIA's own
    NGX libraries carry a changelist number as OriginalFilename and "DLSS" as InternalName, so a library that says
    nothing of itself is taken (found["named"] False: the card says that it cannot confirm what it is)."""
    kind, mark = authenticode.described(path), signed(path, fresh)
    names = kind["names"]
    said = "; ".join(f"{k}: {names[k]}" for k in ("ProductName", "InternalName", "OriginalFilename", "FileVersion")
                     if names.get(k)) or "ресурса версии нет"
    words = " ".join(names.values()).casefold()
    found = dict(signature=mark, said=said, named=any(m in words for m in item["markers"]))
    if kind["machine"] != "x64" or not kind["dll"]:
        what = "не программа Windows" if not kind["machine"] else kind["machine"] + (", DLL" if kind["dll"] else ", EXE")
        return f"это не 64-разрядная библиотека DLL ({what})", found
    if mark["state"] != "valid":
        return mark["detail"], found
    if mark["signer"] != item["signer"]:
        return f"файл подписал «{mark['signer'] or 'имя не прочитано'}», а нужна подпись «{item['signer']}»", found
    if re.fullmatch(r"nvngx_\w+\.dll", name.casefold()) and name.casefold() != item["file"]:
        return f"это другая библиотека NVIDIA NGX ({name})", found
    own = [names.get(k, "").strip().casefold() for k in ("OriginalFilename", "InternalName")]
    if not found["named"] and (any(o.casefold() in words for o in item["others"])
                               or any(n.endswith(".dll") and n != item["file"].casefold() for n in own)):
        return f"это другая библиотека NVIDIA ({said})", found
    return None, found


def stamp(when, lead=" "):
    """A moment of this PC's clock as the cards write it, after `lead`; "" for what is no such moment."""
    if isinstance(when, (int, float)) and not isinstance(when, bool):
        with contextlib.suppress(ValueError, OverflowError, OSError):
            return lead + time.strftime("%d.%m.%Y %H:%M", time.localtime(when))
    return ""


def imported(root):
    """What was imported for the entries accepted by a signature: {id: {sha, size, signer, said, picked, when}}.
    {} without the file, when it is not what this module wrote, or when a link stands in the way (it is not
    followed). Only read: a look at the cards changes nothing, a file that is not JSON stays as it is until the next
    import writes it anew."""
    try:
        with open(within(root.parent, RECORD), encoding="utf-8-sig") as f:
            kept = json.load(f)
    except (OSError, ValueError, Error):
        return {}
    return {k: v for k, v in kept.items() if isinstance(v, dict)} if isinstance(kept, dict) else {}


def note(root, key, record):
    """Keeps (None: forgets) what was imported under `key`, so that "Проверить" can say whether the file is still
    the one that was imported. Not being able to write it does not undo an import."""
    kept = imported(root)
    if kept.pop(key, None) is None and record is None:
        return
    if record:
        kept[key] = record
    with contextlib.suppress(OSError, Error):
        common.write_json_file(str(within(root.parent, RECORD)), kept)


def held(root, key, fresh=False):
    """What stands in the place of an import-only file: {state: missing | ok | changed | link, found: its SHA-256,
    why: the reason an entry accepted by its signature does not take it, named: whether its version resource says
    what it is (such an entry only), lines: what its row says besides}.
    link: a link stands there or the path leaves the runtime's folder; it is never followed (within)."""
    item = IMPORTS[key]
    try:
        path = within(root, Path(item["folder"])/item["file"])
    except Error:
        return dict(state="link", found=None, why=None, named=None, lines=[])
    if not path.is_file():
        return dict(state="missing", found=None, why=None, named=None, lines=[])
    st = path.stat()
    token = (path, st.st_size, st.st_mtime_ns, st.st_ino)
    value = (not fresh and CACHE.get(token)) or sha(path)
    CACHE[token] = value
    if item.get("accept") != "signature":
        lines = [signature_line(item, signed(path, fresh))] if item["signer"] else []
        return dict(state="ok" if value == item["sha"] else "changed", found=value, why=None, named=None, lines=lines)
    why, found = judged(item, path, fresh=fresh)
    was = imported(root).get(key) or {}
    lines = [signature_line(item, found["signature"]),
             "Ресурс версии: " + found["said"] + ".",
             f"Не менялся с импорта{stamp(was.get('when'))}: SHA-256 тот же." if was.get("sha") == value else
             "Изменён после импорта: SHA-256 уже другой." if was else
             "Записи об импорте нет: файл положен в папку не лаунчером."]
    return dict(state="changed" if why else "ok", found=value, why=why, named=found["named"], lines=lines)


def stage(key, temp, source):
    """The player's file copied into the staging folder and checked there: only the pinned file is accepted (by its
    size, where one is pinned, and its SHA-256), or, for an entry without a pin, a file that `judged` takes by its
    signature; a refusal says why. ([(its place under bin, the copy)], what to remember of it or None)."""
    item = IMPORTS[key]
    if not source.is_file():
        raise Error("Файл не найден: " + source.name)
    size = source.stat().st_size
    if item["size"] and size != item["size"]:
        raise Error(f"Файл отклонён: его размер {spaced(size)} байт, а закреплённый размер «{item['title']}» — "
                    f"{spaced(item['size'])} байт. Файл неполный (загрузка или копирование оборвались) или это "
                    "другая версия.")
    if not 0 < size <= item.get("limit", 1 << 30):
        raise Error(f"Файл отклонён: его размер {spaced(size)} байт, это не {item['file']}.")
    out = temp/item["file"]
    shutil.copyfile(source, out)
    with out.open("rb+") as f:          # on the disk before it is judged and put in place
        os.fsync(f.fileno())
    found = sha(out)
    if item.get("accept") == "signature":
        why, facts = judged(item, out, source.name)
        if why:
            raise Error(f"Файл отклонён: {why}. «{item['title']}» принимается только как 64-разрядная DLL с "
                        f"действительной подписью Authenticode «{item['signer']}».")
        return [(Path(item["folder"])/item["file"], out)], dict(
            sha=found, size=size, signer=facts["signature"]["signer"], said=facts["said"], picked=source.name,
            when=int(time.time()))
    if found != item["sha"]:
        other = next((v["title"] for v in IMPORTS.values() if v["sha"] == found), None)
        raise Error(f"Файл отклонён: его SHA-256 начинается с {found[:16]}, а закреплённый SHA-256 «{item['title']}» — "
                    f"с {item['sha'][:16]}. " + (f"Это «{other}»: такой файл импортируется в своей строке." if other else
                                                 "Принимается только эта версия: другой, неполный или изменённый файл "
                                                 "лаунчер не устанавливает."))
    return [(Path(item["folder"])/item["file"], out)], None


def bring(ctx, body):
    """Import of a file the player already has: picked in the system's dialog, staged, checked, then put in its
    folder with a backup of what it replaces (commit). The launcher downloads none of these files."""
    key = common.arg_str(body,"id",max_len=16)
    if key not in IMPORTS:
        raise Error("Такого компонента для импорта нет.", status=404)
    with operation(ctx):
        root = base(ctx)
        if not root or not root.is_dir():
            raise Error("Выберите установленную сборку Cognac.")
        chosen = ctx.pick_file(IMPORTS[key]["title"]+": "+IMPORTS[key]["file"], "",
                               (("Библиотеки DLL", "*.dll"), ("Все файлы", "*.*")))
        if not chosen:
            return dict(experimental(ctx), cancelled=True)
        with staging(root) as tmp:
            files, record = stage(key, Path(tmp), Path(chosen))
            with changing(ctx, root) as backup:
                commit(root, files, backup)
                note(root, key, record)
        return dict(experimental(ctx), imported=key)


def remove(ctx, body):
    """Takes an imported file out of the runtime: moved into the runtime's backup folder, never erased."""
    key = common.arg_str(body,"id",max_len=16)
    if key not in IMPORTS:
        raise Error("Такого компонента для импорта нет.", status=404)
    if body.get("confirm") is not True:
        raise Error("Удаление не подтверждено.")
    with operation(ctx):
        root = base(ctx)
        if not root or not root.is_dir():
            raise Error("Выберите установленную сборку Cognac.")
        rel = Path(IMPORTS[key]["folder"])/IMPORTS[key]["file"]
        target = within(root, rel)
        if not target.is_file():
            raise Error("Файл не установлен: удалять нечего.", status=404)
        with changing(ctx, root, "удалить компонент") as backup:
            try:
                (backup/rel).parent.mkdir(parents=True, exist_ok=True)
                os.replace(target, backup/rel)
            except OSError as err:
                raise Error("Не удалось переместить файл в backup. " + str(err)) from None
            note(root, key, None)
        CACHE.clear()
        return dict(experimental(ctx), removed=key, moved_to=str(backup/rel))


def fact(ident, label, text, state="note"):
    """One line of a card: what was looked at, what was found, and ok | warn (the player can fix it) | note."""
    return dict(id=ident, label=label, text=text, state=state)


def row(key, have, tag=None, mine=None):
    """An import-only file as its row on a card shows it. `mine`: the file this PC's card needs (the tag says so
    unless told otherwise)."""
    item = IMPORTS[key]
    path = "bin\\"+item["folder"]+"\\"+item["file"]
    spec = path + (f" · {spaced(item['size'])} байт" if item["size"] else "") + (
        " · SHA-256 " + item["sha"] if item["sha"] else f" · по подписи Authenticode «{item['signer']}»")
    return dict(id=key, title=item["title"], description=item["description"], note=item["note"],
                version=item["version"], path=path, sha=item["sha"], size=item["size"], spec=spec, tag=tag,
                mine=bool(tag) if mine is None else mine, **have)


def declares(pc, feature, name, unknown=None):
    """(whether the active runtime declares the feature, the card's line that says so). `unknown`: why this PC's
    account is not there at all (this_pc)."""
    runtime = pc.get("runtime") or {}
    if feature in (runtime.get("features") or []):
        return True, fact("runtime", "Активный рантайм", f"Объявляет функцию «{feature}»: {name} в нём есть.", "ok")
    if unknown:
        return False, fact("runtime", "Активный рантайм", "Нет данных: " + unknown + ".")
    if not runtime.get("active"):
        return False, fact("runtime", "Активный рантайм", "Не пакет Cognac: объявленных функций у него нет.")
    return False, fact("runtime", "Активный рантайм", f"Не объявляет функцию «{feature}»: {name} в этом рантайме нет.")


def said(pc, feature, name):
    """The runtime's own line about the feature in the log of its last run, shown as written. Its first words are
    explained where they are the runtime's known ones (LOG_WORDS: "not there: switched off" is no refusal, "not
    there: refused" is one). In any other line only "not there", this runtime's words for a thing it could not use
    (backend/machine.py reads its other lines the same way), is taken as a refusal; nothing else is interpreted."""
    log = pc.get("log") or {}
    line, day = (log.get("features") or {}).get(feature), stamp(log.get("when"), " от ")
    if line:
        known = next((w for w in LOG_WORDS if str(line).casefold().startswith(w[0])), None)
        if known:
            return fact("log", "Последний запуск", f"Журнал{day}: {known[1]}. Строка рантайма: {line}", known[2])
        return fact("log", "Последний запуск", f"Журнал{day}, строка рантайма: {line}",
                    "warn" if re.search(r"\bnot there\b", str(line), re.I) else "note")
    if log:
        return fact("log", "Последний запуск", f"В журнале{day} рантайм ничего не написал о {name}.")
    return fact("log", "Последний запуск", "Журнала запуска нет: после запуска с включённой функцией здесь будет "
                "строка рантайма.")


def lurking(folder, name, depth=4):
    """The first file of that name in `folder` or up to three folders below it, the way the runtime looks for a
    library in the folder of NVIDIA's NGX models (framewarp.rs find_file_recursive); None without one."""
    try:
        entries = sorted(folder.iterdir()) if depth else []
    except OSError:
        return None
    return next((p for p in entries if p.name.casefold() == name and p.is_file()), None) or next(
        (hit for hit in (lurking(p, name, depth-1) for p in entries if p.is_dir()) if hit), None)


def warp_library(root, key, have, fresh=False):
    """(the card's line about the library of Frame Warp, whether the runtime will find one it can use). A runtime
    started by its package's launch script takes the first it finds in bin\\dlss (the script names that folder to
    it), beside its EXE, in bin\\streamline, then in the folder of NVIDIA's NGX models (runtime-next framewarp.rs
    latewarp_folders, latewarp_dll_path); only bin\\dlss is the launcher's to fill, the rest is only read."""
    item = IMPORTS[key]
    places = []                 # (where in words, why it is not accepted or None, its resource names it), in that order
    for sub in item["looked"] if root else ():
        where = "в сборке: bin\\" + ("" if sub == "." else sub + "\\") + item["file"]
        if sub == item["folder"]:
            if have["state"] in ("ok", "changed"):
                places.append((where, have["why"], have["named"]))
            continue
        with contextlib.suppress(Error):
            path = within(root, Path(sub)/item["file"])
            if path.is_file():
                why, found = judged(item, path, fresh=fresh)
                places.append((where, why, found["named"]))
    models = lurking(Path(item["system"]), item["file"])
    if models:
        why, found = judged(item, models, fresh=fresh)
        places.append((f"в папке моделей NGX драйвера NVIDIA: {models}", why, found["named"]))
    if not places:
        return fact("library", "Библиотека", ("" if root else "Сборка Cognac не выбрана. ") + f"{item['file']} нет ни "
                    "в сборке, ни в папке моделей NGX драйвера NVIDIA. Импортируйте её из игры с Reflex 2 кнопкой "
                    "«Импорт» в её строке.", "warn" if root else "note"), False
    (where, why, named), more = places[0], "; ".join(p[0] for p in places[1:])
    text = f"Найдена {where}. " + (
        f"Но этот файл рантайму не подойдёт: {why}." if why else
        "Подпись NVIDIA действительна: рантайм возьмёт её сам." + ("" if named else " " + UNNAMED))
    return fact("library", "Библиотека", text + (f" Рантайм берёт первую найденную; есть ещё {more}." if more else ""),
                "warn" if why else "ok" if named else "note"), not why      # not "fits" for what cannot be confirmed


def warp_card(root, pc, fresh=False, unknown=None):
    """Reflex 2 Frame Warp: what it is, the NVIDIA library it needs (imported, never downloaded), whether the active
    runtime declares it and the card fits. Nothing is switched on here."""
    gpu = pc.get("adapter") or {}
    declared, runtime = declares(pc, "frame-warp", "Frame Warp", unknown)
    model, rtx = gpu.get("model") or gpu.get("name") or "Видеокарта", gpu.get("class") in (*RTX, "rtx")
    other = bool(gpu) and not rtx and gpu.get("class") not in (None, "unknown")
    if rtx:
        card = fact("gpu", "Видеокарта", model + ": GeForce RTX. По данным NVIDIA подходит любая видеокарта GeForce "
                    "RTX.", "ok")
    elif other:
        card = fact("gpu", "Видеокарта", model + ": не GeForce RTX. По данным NVIDIA для Frame Warp нужна видеокарта "
                    "GeForce RTX.")
    else:
        card = fact("gpu", "Видеокарта", model + ": не распознана." if gpu else "Не определена.")
    key = next(iter(of("frame-warp")))
    have = held(root, key, fresh) if root else dict(NOWHERE)
    library, usable = warp_library(root, key, have, fresh)
    if library["state"] == "warn" and not usable and have["state"] in ("missing", "unknown") and not (declared and rtx):
        library["state"] = "note"               # nothing to fix where the feature cannot be used anyway
    pairs = "frame-warp-with-dlss-fg" in ((pc.get("runtime") or {}).get("features") or [])
    checks = [runtime, card, library,
              fact("fps", "Частота кадров", "NVIDIA рекомендует больше 70 FPS для хорошего качества: при 20–30 FPS "
                   "ожидайте артефакты по краям кадра."),
              fact("pairs", "Генерация кадров", "С генерацией кадров FSR и XeSS Frame Warp приостанавливается. С DLSS "
                   "Frame Generation он работает экспериментально, " + (
                       "и этот рантайм объявляет такую пару («frame-warp-with-dlss-fg»)." if pairs else
                       "и только в рантайме, который объявляет «frame-warp-with-dlss-fg»: этот её не объявляет.")
                   + " Нужно включённое масштабирование."),
              said(pc, "frame-warp", "Frame Warp")]
    warns = sum(c["state"] == "warn" for c in checks)
    ready = declared and rtx and usable and not warns
    state = (("ok", "Можно включить") if ready else ("note", "Нет данных") if unknown else
             ("note", "Нужна GeForce RTX") if other else ("note", "Нет в активном рантайме") if not declared else
             ("note", "Видеокарта не определена") if not rtx else ("warn", f"Проверить · {warns}") if warns else
             ("note", "Сборка не выбрана"))
    return dict(
        title="Reflex 2 Frame Warp", download=False, declared=declared, ready=ready, state=state[0], state_text=state[1],
        facts=["Frame Warp сдвигает готовый кадр по последнему положению камеры. В Cognac Next его выполняет "
               "библиотека NVIDIA nvngx_latewarp.dll (NGX, функция 15); в прежнем рантайме Cognac Frame Warp нет.",
               "NVIDIA не опубликовала SDK Reflex 2 и не выкладывает эту библиотеку отдельно, поэтому Cognac её не "
               "скачивает: скачать её неоткуда. Она поставляется с играми, в которых есть Reflex 2: импортируйте "
               "свой экземпляр."],
        files=[row(key, have, "Для вашей RTX можно установить" if rtx else None)], checks=checks,
        enable=(("Видеокарта, рантайм и библиотека на месте: Frame Warp можно включить. " if library["state"] == "ok" else
                 "Видеокарта и рантайм подходят, файл с подписью NVIDIA на месте: Frame Warp можно включить, хотя "
                 "что это именно его библиотека, лаунчер подтвердить не может. ")
                + "Работает ли он на этом ПК, лаунчер заранее не знает: после запуска смотрите строку «Последний "
                  "запуск». " if ready else "")
        + SWITCH.format("Reflex 2 Frame Warp"),
        credit="Код рантайма вокруг библиотеки (предсказание поворота камеры, калибровка, поля сдвига) адаптирован из "
               "VODKA v0.7.4 и tomk134/vodka-fw (Build 21), лицензия GPL-3.0-or-later; калибратор осей — из "
               "chasmlol/reflex2-framewarp-reshade.")


def system_fact(item):
    kind = system()
    name = {"windows": "Windows", "wine": "Wine или Proton", "other": "Не Windows"}[kind]
    if not item["native_windows"]:
        return fact("system", "Система", name + ": требование к системе для этого бэкенда не задано.")
    if kind == "windows":
        return fact("system", "Система", "Windows: подходит, этому бэкенду нужна обычная Windows.", "ok")
    return fact("system", "Система", name + ": этому бэкенду нужна обычная Windows, без Wine и Proton.", "warn")


def driver_fact(item, driver):
    number, need = driver_number(driver), driver_number(item["driver"])
    if not need:
        return fact("driver", "Драйвер NVIDIA", (str(driver) if driver else "Версия не определена")
                    + ": минимальная версия для этого бэкенда не задана.")
    if not number:
        return fact("driver", "Драйвер NVIDIA", f"Версия не определена ({driver or 'нет данных'}): нужен "
                    f"{item['driver']} или новее.", "warn")
    if number < need:
        return fact("driver", "Драйвер NVIDIA", f"{driver}: старее {item['driver']}. Обновите драйвер NVIDIA.", "warn")
    return fact("driver", "Драйвер NVIDIA", f"{driver}: подходит, нужен {item['driver']} или новее.", "ok")


def library_fact(item, have, first=None):
    """The line about the library a card's backend needs. `first`: (title, state) of the file the runtime tries
    before it on this card when that one is imported (NVIDIA's signed original on RTX 20/30/40)."""
    path = "bin\\"+item["folder"]+"\\"+item["file"]
    tail = f" «{first[0]}» импортирован: рантайм сначала пробует его." if first and first[1] == "ok" else ""
    if have["state"] == "ok":
        return fact("library", "Библиотека", f"{path}: {item['version']}, SHA-256 совпал с закреплённым." + tail, "ok")
    if have["state"] == "missing":
        return fact("library", "Библиотека", path + ": файла нет. Импортируйте его кнопкой «Импорт» в его строке."
                    + tail, "warn")
    if have["state"] == "changed":
        return fact("library", "Библиотека", f"{path}: другой файл (SHA-256 начинается с {have['found'][:16]}…, а не с "
                    f"{item['sha'][:16]}…). Его версия лаунчеру неизвестна: импортируйте закреплённый файл." + tail,
                    "warn")
    if have["state"] == "link":
        return fact("library", "Библиотека", path + ": на этом месте ссылка, или путь ведёт за пределы сборки. По "
                    "ссылкам лаунчер не ходит: уберите её и импортируйте файл.", "warn")
    return fact("library", "Библиотека", "Сборка Cognac не выбрана: проверить файл негде.")


def neural_card(root, pc, fresh=False, unknown=None):
    """DLSS 5 Neural Rendering: the two files a player may import, which of them his card takes (by the architecture
    the driver reports, never by the model number alone), what else that needs on this PC, and the matrix. No
    combination is called working unless components.json lists it as verified."""
    gpu, entries = pc.get("adapter") or {}, of("neural-rendering")
    declared, runtime = declares(pc, "neural-rendering", "Neural Rendering", unknown)
    cls, model = gpu.get("class"), gpu.get("model") or gpu.get("name") or "Видеокарта"
    if cls in RTX and gpu.get("class_source") == "nvml" and gpu.get("architecture"):
        mine = cls
        card = fact("gpu", "Видеокарта", f"{model}: архитектура {str(gpu['architecture']).capitalize()} по данным "
                    f"драйвера, строка «{dict(NR_ROWS)[cls]}».", "ok")
    elif cls in (*RTX, "rtx"):
        mine = None
        card = fact("gpu", "Видеокарта", model + ": архитектура не прочитана из драйвера NVIDIA. По одному номеру "
                    "модели бэкенд не выбирается (RTX 5000 Ada — не RTX 50): обновите данные на странице «Настройка "
                    "ПК».", "warn")
    elif not gpu or cls in (None, "unknown"):
        mine, card = None, fact("gpu", "Видеокарта", model + ": не распознана." if gpu else "Не определена.")
    else:
        mine, card = "other", fact("gpu", "Видеокарта", model + ": не GeForce RTX, бэкенда для неё нет.")
    have = {k: held(root, k, fresh) if root else dict(NOWHERE) for k in entries}
    matrix = []
    for ident, label in NR_ROWS:
        key = next((k for k, v in entries.items() if ident in v["cards"]), None)
        item, first = entries.get(key), next((k for k, v in entries.items() if ident in v.get("tried_first", ())), None)
        matrix.append(dict(
            id=ident, label=label, backend=key, first=first, current=ident == mine,
            backend_text=(item["title"]+" → bin\\"+item["folder"] + (
                f". Если импортирован «{entries[first]['title']}» (bin\\{entries[first]['folder']}), рантайм сначала "
                "пробует его." if first else "")) if item else "нет: нужна видеокарта GeForce RTX",
            driver="—" if not item else item["driver"]+" или новее" if item["driver"] else "минимальная версия не задана",
            verified=bool(item) and ident in item["verified"],
            state_text="бэкенда нет" if not item else "проверено" if ident in item["verified"] else UNVERIFIED))
    here = next((r for r in matrix if r["current"]), {})
    key, first = here.get("backend"), here.get("first")
    checks = [card]
    if key:
        checks += [system_fact(entries[key]), driver_fact(entries[key], gpu.get("driver")),
                   library_fact(entries[key], have[key], (entries[first]["title"], have[first]["state"]) if first else None)]
    checks += [runtime, said(pc, "neural-rendering", "Neural Rendering")]
    warns = sum(c["state"] == "warn" for c in checks)
    ready = bool(key) and declared and not warns and have[key]["state"] == "ok"
    state = (("ok", "Условия выполнены · " + here["state_text"]) if ready else
             ("note", "Нет данных") if unknown else ("note", "Нужна GeForce RTX") if mine == "other" else
             ("note", "Нет в активном рантайме") if not declared else ("warn", f"Проверить · {warns}") if warns else
             ("note", "Видеокарта не определена") if not key else ("note", "Сборка не выбрана"))
    return dict(
        title="DLSS 5 Neural Rendering", declared=declared, ready=ready, current=mine, backend=key,
        state=state[0], state_text=state[1],
        facts=["Cognac не скачивает и не распространяет эти файлы: распространять нельзя ни библиотеку NVIDIA, ни "
               "сборку openNR. Импортируется файл, который у вас уже есть: он копируется во временную папку, "
               "проверяется и только потом ставится в свою папку сборки; прежний файл сохраняется в backup.",
               SIGNATURE],
        signature=SIGNATURE, checks=checks, matrix=matrix,
        files=[row(k, have[k], "Для этой видеокарты" if k == key else "Рантайм пробует первым" if k == first else None,
                   k == key) for k in entries],
        cost="Расход видеопамяти и времени кадра: нет данных до замера.",
        enable=SWITCH.format("DLSS 5 Neural Rendering"))


def experimental(ctx, fresh=False):
    """The cards of the experimental features: {root, pc {error, fixture, adapter}, frame_warp, neural}. Reads only;
    with `fresh` the imported files are hashed and their signatures judged anew ("Проверить")."""
    root, (pc, unknown) = base(ctx), this_pc(ctx)
    made_up = pc.get("fixture")
    label = str(made_up.get("title") or made_up.get("name") or "") if isinstance(made_up, dict) else ""
    return {"root": str(root or ""),
            "pc": {"error": unknown, "adapter": (pc.get("adapter") or {}).get("name"),
                   "fixture": None if made_up is None else
                   "Оборудование на карточках — тестовые данные, а не этот ПК" + (": " + label if label else "") + "."},
            "frame_warp": warp_card(root, pc, fresh, unknown), "neural": neural_card(root, pc, fresh, unknown)}


def _updates(ctx):
    module = ctx.module("updates")
    if module is None:
        raise Error("Модуль обновлений не загружен.")
    return module


def check(ctx):
    """Launcher 1.3.0's question, answered from the signed update manifest (backend/updates.py)."""
    if not ctx.can_run or ctx.isolated:
        return dict(available=False, current=common.VERSION, preview=True)
    info = _updates(ctx).status(ctx)
    launcher = info.get("launcher") or {}
    return dict(current=common.VERSION, latest=launcher.get("latest") or common.VERSION,
                available=bool(launcher.get("available")), portable=bool(launcher.get("portable")),
                size=launcher.get("size") or 0, signed=True)


def update(ctx, body):
    """Only signed releases are installed: the launcher part of the update centre's job."""
    return _updates(ctx).apply(ctx, {"what": "launcher"})


def routes(ctx):
    return {("GET","/api/components/list"):lambda q: listing(ctx),
            ("POST","/api/components/install"):lambda b: install(ctx,b),
            ("POST","/api/components/open"):lambda b: folder(ctx,b),
            ("GET","/api/components/experimental"):lambda q: experimental(ctx,common.arg_bool(q,"refresh",False)),
            ("POST","/api/components/import"):lambda b: bring(ctx,b),
            ("POST","/api/components/remove"):lambda b: remove(ctx,b),
            ("GET","/api/components/version"):lambda q: check(ctx),
            ("POST","/api/components/update"):lambda b: update(ctx,b)}
