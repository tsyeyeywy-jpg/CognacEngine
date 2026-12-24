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
# Manual imports keep their own acceptance rules. Downloads require an additional
# pin on the exact container. No URLs or file names come from a request or saved queue.
IMPORTS = CATALOG.pop("import-only")
MODEL_PACKAGES = {
    "nr-compat": dict(source="RankFTW/rhi-repo/releases/download/dlssnr-310.9.16/nvngx_dlssnr_310.9.16.zip",
                      digest="dbeb1f2790b5c621887db99b1a56ac8bd5cb35207e8c074cbb806710f7460cab",
                      size=192378839, unpacked=276162560),
    "nr": dict(source="RankFTW/rhi-repo/releases/download/dlssnr-310.9.16-nvidia/nvngx_dlssnr_310.9.16-nvidia.zip",
               digest="5277355f0578d36f2a25413d8c7ff4c6f9966cea5bad714305f23b20173e09f6",
               size=184678049, unpacked=266424944),
    "latewarp": dict(source="skuza-oss/vodka-runtimes/releases/download/latewarp-310.7/nvngx_latewarp.dll",
                     digest="4cd075c1602458f731480db39c8c84965fb15c36e77c5ecc3304a6c199a893d2",
                     size=931952),
}


def model_spec(key):
    package = MODEL_PACKAGES[key]
    return dict(url="https://github.com/" + package["source"], id=package["digest"],
                title=IMPORTS[key]["title"], limit=package["size"], size=package["size"])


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
        raise Error("The path goes beyond the selected folder.")
    return target


def fetch(url, dest, expected, limit=400 << 20):
    with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent":"Cognac/"+common.VERSION}),
                                timeout=45) as r, dest.open("xb") as out:
        if not r.url.startswith("https://"):
            raise Error("Required HTTPS.")
        while chunk := r.read(1 << 20):
            if out.tell()+len(chunk) > limit:
                raise Error("The file exceeds the size limit.")
            out.write(chunk)
    if sha(dest) != expected:
        raise Error("The downloaded file failed SHA-256 verification.")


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
    missing, changed, invalid = [], [], []
    size = updated = 0
    publishers = set()
    expected = item.get("signer")
    for f in item["files"]:
        if f.get("debug"):
            continue
        path = within(base_dir, Path(item["folder"])/f["path"])
        if not path.is_file():
            missing.append(f["path"])
        else:
            st = path.stat()
            token = (path, st.st_size, st.st_mtime_ns, st.st_ino)
            value = CACHE.get(token) or sha(path)
            if len(CACHE)>256: CACHE.clear()
            CACHE[token] = value
            size += st.st_size
            updated = max(st.st_mtime, updated)
            if value != f["sha"]:
                changed.append(f["path"])
            elif expected and path.suffix.lower()==".dll":
                mark = signed(path)
                if mark["state"]!="valid" or mark["signer"]!=expected:
                    invalid.append(f["path"])
                    changed.append(f["path"])
                else:
                    publishers.add(mark["signer"])
    good = not (missing or changed)
    return dict(id=key, title=item["title"], description=item["description"], folder=item["folder"],
                optional=item["optional"], missing=missing, changed=changed, ok=good, invalid=invalid,
                version=item.get("version"), installed=item.get("version") if good else None,
                size=size, updated=updated, signers=sorted(publishers), usage=item.get("usage"),
                dependencies=item.get("dependencies",[]), url=(item.get("archive") or item["files"][0]).get("url"))


SETUP_JOB = "component-setup"


def runtime_info(ctx):
    rt = ctx.module("runtimes")
    return rt.cognac_info(ctx) if hasattr(rt, "cognac_info") else {}


def generator(values):
    choice = values.get("fg_gen", "auto")
    if choice != "auto":
        return choice
    return "mvfg" if values.get("fg") in ("3x", "4x", "5x", "6x") else "fsr"


def required(ctx, info=None):
    values = (runtime_info(ctx) if info is None else info).get("values", {})
    keys = ["agi", "sdl"]
    up = values.get("upscaler")
    if up in ("dlss", "fsr", "xess"):
        keys.append(up)
    if values.get("fg") not in (None, "off", "0"):
        dep = {"dlss": "sl", "fsr": "fsr", "xess": "xess"}.get(generator(values))
        if dep:
            keys.append(dep)
    if values.get("mfg_unlocker") == "1":
        keys.append("mfg")
    return resolve(keys)


def supported_keys(info):
    declared = set(info.get("features") or [])
    up = set(info.get("upscalers", ("dlss", "fsr", "off")))
    keys = {"agi", "sdl"} | up.intersection({"dlss", "fsr", "xess"})
    if "2x" in info.get("fg", []):
        keys.add("fsr")
    for key, features in {"sl": {"fg-dlss", "streamline", "dlss_fg"}, "rr": {"ray_reconstruction", "ray-reconstruction"},
                          "mfg": {"mfg-unlocker", "mfg_unlocker"}, "int8": {"dlss_int8", "dlss-int8"},
                          "xess": {"xess"}}.items():
        if features & declared:
            keys.add(key)
    return set(resolve(k for k in keys if k in CATALOG))


def city_gpu(ctx, info):
    if "city-streamline" not in info.get("features", ()):
        return None
    hw = ctx.module("hardware")
    card = hw.adapter(ctx) if hasattr(hw, "adapter") else None
    if not card or card.get("class_source") != "nvml" or not card.get("architecture"):
        return "unknown"
    return card.get("class") or "unknown"


def ampere_fg(ctx, info):
    return "city-ampere-fg" in info.get("features", ()) and city_gpu(ctx, info) == "rtx30"


def switches(info, key):
    values = info.get("values", {})
    choices = info.get("choices", {})
    result = []
    if key in ("dlss", "fsr", "xess") and {key, "off"} <= set(choices.get("upscaler", [])):
        result.append({"key": "upscaler", "label": "Upscaling", "on": values.get("upscaler") == key})
    if key == "fsr" and {"off", "2x"} <= set(choices.get("fg", [])) and "fsr" in choices.get("upscaler", []):
        result.append({"key": "frames", "label": "Generation 2×", "on": values.get("fg") == "2x" and generator(values) == "fsr"})
    if key == "sl" and "dlss" in choices.get("fg_gen", []) and "2x" in choices.get("fg", []):
        result.append({"key": "dlss_fg", "label": "Generation DLSS", "on": generator(values) == "dlss"
                       and values.get("fg", "off") != "off"})
    if key == "mfg" and "1" in choices.get("mfg_unlocker", []):
        result.append({"key": "mfg_unlocker", "label": "MFG", "on": values.get("mfg_unlocker") == "1"})
    return result


def toggle(ctx, body, job_id=None):
    key = common.arg_str(body, "id", max_len=16)
    control = common.arg_str(body, "control", max_len=16)
    enabled = common.arg_bool(body, "enabled")
    with operation(ctx, job_id):
        rt = ctx.module("runtimes")
        with rt._lock:
            root = base(ctx)
            if not root or str(root) != body.get("root"):
                raise Error("Assembly changed. Update the list.")
            info = runtime_info(ctx)
            if key in IMPORTS:
                name = "frame_warp" if key == "latewarp" else "neural"
                if control != name or IMPORTS[key]["feature"] not in info.get("features", []):
                    raise Error("This build does not support the selected module.")
                patch = {name: "0"}
                if enabled:
                    card = experimental(ctx, fresh=True)[name]
                    if name == "neural" and card["backend"] != key:
                        raise Error("For the selected graphics card you need a different model.")
                    if not card["ready"]:
                        reason = next((c["text"] for c in card["checks"] if c["state"] == "warn"), card["state_text"])
                        raise Error("Couldn’t get it on. " + reason)
                    if not inspect(root, "dlss")["ok"]:
                        raise Error("First set up DLSS Super Resolution.")
                    patch = {name: "1", "upscaler": "dlss"}
                    if name == "frame_warp" and "city-warp-direct" in info["features"]:
                        patch["fg"] = "off"
                        if "mfg_unlocker" in info.get("choices", {}):
                            patch["mfg_unlocker"] = "0"
                rt._ve_settings(ctx, patch)
                invalidate(ctx)
                return listing(ctx)
            option = next((s for s in switches(info, key) if s["key"] == control), None)
            if not option or key not in supported_keys(info):
                raise Error("This build does not support the switch.")
            values = info["values"]
            if option["on"] != enabled:
                coupled = key in ("sl", "mfg") and ampere_fg(ctx, info)
                if enabled and any(not inspect(root, k)["ok"] for k in resolve(["mfg" if coupled else key])):
                    raise Error("First, install the component and its dependencies.")
                if control == "upscaler":
                    patch = {"upscaler": key if enabled else "off"}
                    if not enabled:
                        patch["fg"] = "off"
                elif coupled:
                    patch = ({"fg": "2x", "fg_gen": "dlss", "upscaler": "dlss", "mfg_unlocker": "1"}
                             if enabled else {"fg": "off", "fg_gen": "auto", "mfg_unlocker": "0"})
                elif control == "dlss_fg":
                    patch = {"fg": "2x", "fg_gen": "dlss", "upscaler": "dlss"} if enabled else {"fg": "off", "fg_gen": "auto"}
                elif control == "mfg_unlocker":
                    patch = {"mfg_unlocker": "1" if enabled else "0"}
                else:
                    patch = {"fg": "2x" if enabled else "off"}
                    if enabled and values.get("upscaler") == "off":
                        patch["upscaler"] = "fsr"
                    if enabled and generator({**values, **patch}) != "fsr":
                        patch["fg_gen"] = "fsr"
                if "city-warp-direct" in info.get("features", []):
                    if patch.get("fg", "off") != "off" or patch.get("upscaler", "dlss") != "dlss":
                        patch["frame_warp"] = "0"
                    if patch.get("upscaler", "dlss") != "dlss":
                        patch["neural"] = "0"
                rt._ve_settings(ctx, patch)
        invalidate(ctx)
        return listing(ctx)


def invalidate(ctx):
    updates = ctx.module("updates")
    if hasattr(updates, "_set_state"):
        updates._set_state(components=None)


def auto_enabled(ctx, root):
    if root and hasattr(ctx, "read_json"):
        settings = ctx.read_json("components-auto", {})
        # On a fresh City install fetch only required packages. Respect an explicit opt-out.
        return (isinstance(settings, dict) and
                settings.get(str(root), (root.parent / "cognac-runtime.json").is_file()) is True)
    return False


def library_path(ctx, key):
    """A versioned installation outside the runtime search path. Never accept a location from a request."""
    queue = getattr(ctx, "transfers", None)
    if not queue:
        return None
    folder = Path(ctx.settings_dir) / "packages-v2" / "library"
    digest = hashlib.sha256(json.dumps(CATALOG[key]["files"], sort_keys=True).encode()).hexdigest()
    target = folder / key / digest[:20]
    if target.resolve() != target.absolute() or not target.resolve().is_relative_to(Path(ctx.settings_dir).resolve()):
        raise Error("The Component Library Path is not available.")
    return target


def stored(ctx, key):
    folder = library_path(ctx, key)
    if folder and folder.is_dir():
        row = inspect(folder, key)
        if row["ok"]:
            return row
    return None


def library_install(ctx, key, files, packages):
    """Publish only a fully staged package. Keep an altered earlier installation for manual recovery."""
    target = library_path(ctx, key)
    if not target:
        raise Error("Package storage not available.")
    target.parent.mkdir(parents=True, exist_ok=True)
    item = CATALOG[key]
    with tempfile.TemporaryDirectory(dir=target.parent, prefix=".stage-") as temp:
        source = Path(temp) / "package"
        source.mkdir()
        for rel, staged in files:
            dest = within(source, rel)
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(staged, dest)
        # These supplementary notices come from the same SHA-256 checked SDK archive.
        notices = {"int8": ("LICENSE.md",), "sl": ("license.txt", "3rd-party-licenses.md",
            "bin/x64/nis.license.txt", "bin/x64/nvngx_dlss.license.txt", "bin/x64/reflex.license.txt")}
        if key in notices:
            digest = item["archive"]["digest"]
            if sha(packages[digest]) != digest:
                raise Error("The package has been changed during installation.")
            with zipfile.ZipFile(packages[digest]) as z:
                for name in notices[key]:
                    if z.getinfo(name).file_size > 4 << 20:
                        raise Error("Exceeded the size of the license file.")
                    within(source, Path(item["folder"]) / Path(name).name).write_bytes(z.read(name))
        if not inspect(source, key)["ok"]:
            raise Error("Local library inspection not completed.")
        saved = None
        if target.exists():
            saved = target.with_name("backup-" + str(time.time_ns()))
            target.rename(saved)
        try:
            source.rename(target)
        except OSError:
            if saved:
                saved.rename(target)
            raise
    CACHE.clear()


def open_library(ctx, body):
    key = common.arg_str(body, "id", max_len=16)
    if key not in CATALOG or not stored(ctx, key):
        raise Error("The library doesn’t have this package.")
    return ctx.open_folder(str(within(library_path(ctx, key), CATALOG[key]["folder"])))



def cached(ctx, key):
    queue = getattr(ctx, "transfers", None)
    if queue is None:
        return False
    for spec in ctx.module("transfers").sources(CATALOG, [key]):
        path = queue.path(spec)
        if not path.is_file():
            return False
        st = path.stat()
        token = (path, st.st_size, st.st_mtime_ns, st.st_ino)
        if token not in CACHE:
            if len(CACHE) > 256: CACHE.clear()
            CACHE[token] = sha(path)
        if CACHE[token] != spec["id"]:
            return False
    return True


def resolve(keys):
    order=[]
    def visit(k,stack):
        if k in order: return
        if k in stack or k not in CATALOG: raise Error("Check catalog dependencies.")
        for dependency in CATALOG[k].get("dependencies",[]): visit(dependency,stack|{k})
        order.append(k)
    for k in keys: visit(k,set())
    return order


def listing(ctx, fresh=False):
    if fresh:
        CACHE.clear()
        SIGNED.clear()
    root = base(ctx)
    items = []
    if root:
        info = runtime_info(ctx)
        needs = required(ctx, info)
        compatible = supported_keys(info)
        gpu = city_gpu(ctx, info)
        ampere = gpu == "rtx30" and "city-ampere-fg" in info.get("features", ())
        if gpu and not ampere:
            compatible.discard("mfg")
        for key in CATALOG:
            row = inspect(root, key)
            lib = stored(ctx, key) if not row["ok"] else None
            if lib:
                row.update(library=True, library_size=lib["size"], library_updated=lib["updated"],
                           signers=lib["signers"], installed=lib["installed"])
            controls = switches(info, key)
            if gpu and key == "sl" and controls:
                row["title"] = "DLSS Frame Generation 2×"
                log = this_pc(ctx)[0].get("log") or {}
                last = (log.get("frame_generation") or {}).get("streamline") or {}
                row["presented"] = last.get("presented")
                row["usage"] = "Streamline " + row["version"]
                if ampere:
                    controls[0]["bundle"] = "mfg"
                    row["usage"] += " · RTX 30 through MFG-Unlocker · experiment"
                elif gpu not in ("rtx40", "rtx50"):
                    controls[0]["blocked"] = "For generation DLSS compatible GeForce RTX 30, 40 or 50."
            if gpu and key == "mfg":
                row["description"] = "Third-party compatibility module. When activated, it changes the identity GPU It uses a separate cache to generate."
                if ampere:
                    row["usage"] = "Compatibility RTX 30 · It is included with the generation DLSS"
                    controls = []  # single control on the DLSS FG row, never a second independent switch
            row.update(required=key in needs, compatible=key in compatible,
                       switches=controls, cached=not row["ok"] and not lib and cached(ctx, key))
            items.append(row)
    jobs = ctx.jobs.list() if hasattr(ctx.jobs, "list") else []
    job = next((j["id"] for j in jobs if j["name"] == SETUP_JOB and j["state"] == "running"), None)
    return {"root": str(root or ""), "catalog": [{"title": v["title"], "description": v["description"]} for v in CATALOG.values()],
            "items": items, "backup": last_backup(root) if root else None, "auto": auto_enabled(ctx, root),
            "settings": {k: info.get("values", {}).get(k, "0") for k in ("neural", "frame_warp")} if root else {},
            "setup_job": job, "queued": hasattr(ctx, "transfers")}


def last_backup(root):
    for folder in sorted(root.parent.glob("backup/components-*"),reverse=True):
        if not re.fullmatch(r"components-\d+",folder.name) or folder.is_symlink(): continue
        path=within(root.parent,folder/"transaction.json")
        if path.is_file():
            try:
                tx=json.loads(path.read_text("utf8"))
                if tx.get("state")=="installed":
                    return dict(name=folder.name, keys=tx["keys"], time=tx["time"])
            except (ValueError,OSError,KeyError,AttributeError): pass
    return None


def rollback(ctx,body):
    with operation(ctx):
        root=base(ctx)
        last=last_backup(root) if root else None
        if not last or last["name"]!=body.get("name"): raise Error("Update the backup list.")
        folder=within(root.parent,"backup/"+last["name"])
        meta=within(folder,"transaction.json")
        tx=json.loads(meta.read_text("utf8"))
        entries={str(Path(v["folder"])/f["path"]): (v,f) for v in CATALOG.values() for f in v["files"]}
        with changing(ctx,root) as backup, staging(root) as tmp:
            files=[]
            removed=[]
            for name,old in tx["previous"].items():
                if name not in entries: raise Error("Unknown file in the copy.")
                v,f=entries[name]
                dst=within(root,name)
                if not dst.is_file() or sha(dst)!=f["sha"]: raise Error("Files changed after installation, rollback cancelled.")
                if old is None:
                    removed.append((dst,within(backup,name)))
                    continue
                src=within(folder,name)
                if sha(src)!=old: raise Error("Copy damaged.")
                if src.suffix.lower()==".dll" and old!=f["sha"]:
                    mark=signed(src,True)
                    if not v.get("signer") or mark["state"]!="valid" or mark["signer"]!=v["signer"]:
                        raise Error("Previous DLL failed to pass the publisher’s review.")
                temp=Path(tmp)/str(len(files))
                shutil.copy2(src,temp)
                files.append((name,temp))
            moved=[]
            try:
                for path,dest in removed:
                    dest.parent.mkdir(parents=True,exist_ok=True)
                    os.replace(path,dest)
                    moved.append((path,dest))
                commit(root,files,backup)
            except Exception:
                for path,dest in reversed(moved): os.replace(dest,path)
                raise
            common.write_json_file(str(meta),dict(tx,state="rolled-back"))
        invalidate(ctx)
        return listing(ctx,True)


def prepare(key, temp, source=None, packages=None):
    def retrieve(url, path, digest):
        if packages is None:
            fetch(url,path,digest)
        else:
            shutil.copyfile(packages[digest],path)
            if sha(path)!=digest: raise Error("Mistake SHA-256 packet.")
    item = CATALOG[key]
    archive = item["archive"]
    files = []
    with contextlib.ExitStack() as stack:
        if archive and not source:
            path = temp/"source.zip"
            retrieve(archive["url"], path, archive["digest"])
            z = stack.enter_context(zipfile.ZipFile(path))
        for i, f in enumerate(item["files"]):
            if f.get("debug"): continue
            out = temp/str(i)
            if source:
                candidates = [within(source, f[k]) for k in ("path", "member") if k in f]
                chosen = next((p for p in candidates if p.is_file()), None)
                if not chosen or chosen.stat().st_size > 192 << 20:
                    raise Error("No suitable file was found " + f["path"])
                shutil.copyfile(chosen, out)
            elif archive:
                entry = z.getinfo(f["member"])
                if entry.file_size > 192 << 20:
                    raise Error("Exceeded file size in the archive.")
                with z.open(entry) as reader, out.open("xb") as writer:
                    shutil.copyfileobj(reader, writer)
            else:
                retrieve(f["url"], out, f["sha"])
            if sha(out) != f["sha"]:
                raise Error("Mistake SHA-256 for " + f["path"])
            if item.get("signer") and f["path"].lower().endswith(".dll"):
                mark=authenticode.signature(out)
                if mark["state"]!="valid" or mark["signer"]!=item["signer"]:
                    raise Error("The publisher could not confirm "+f["path"]+": "+mark["detail"])
                if authenticode.described(out)["machine"]!="x64": raise Error("We need a library x64.")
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
def operation(ctx, job_id=None):
    if not ctx.can_run or ctx.isolated:
        raise Error("Installation not available in viewing mode.", status=409)
    if not LOCK.acquire(False):
        raise Error("The installation is already underway.", status=409)
    try:
        ctx.require_no_game("update")
        busy = ctx.jobs.running() if job_id is None else any(
            job["state"] == "running" and job["id"] != job_id for job in ctx.jobs.list())
        if busy or getattr(ctx, "update_pending", False):
            raise Error("Wait for launcher operations to be completed.")
        yield
    except (OSError, ValueError, KeyError, zipfile.BadZipFile) as err:
        raise Error("Failed to install files. " + str(err)) from None
    finally:
        LOCK.release()


@contextlib.contextmanager
def changing(ctx, root, what="replace"):
    """A change of the runtime's bin: not while the game runs, not after the build changed, under the runtime's lock.
    Gives the folder of this change in the runtime's backup, where what it replaces or takes out is kept."""
    ctx.require_no_game(what)
    if base(ctx) != root:
        raise Error("The assembly has changed.")
    lock = within(root.parent,"logs/runtime.lock")
    lock.parent.mkdir(exist_ok=True)
    updates=ctx.module("updates")
    guard=updates.runtime_lock(root.parent) if updates else lock.open("ab")
    with guard:
        yield within(root.parent, "backup/components-"+str(time.time_ns()))


def staging(root):
    """A staging folder beside the runtime's bin. What an operation that never ended (a power cut) left there goes
    first: one operation runs at a time (LOCK), and only this module makes folders of that name."""
    for stale in root.parent.glob(".ve-stage-*"):
        shutil.rmtree(stale, ignore_errors=True)
    return tempfile.TemporaryDirectory(prefix=".ve-stage-", dir=root.parent)


def known_folders(ctx, root):
    """Only fixed library locations. No game folders, no drive-wide recursion, no arbitrary target paths."""
    yield root
    rt = ctx.module("runtimes")
    if hasattr(rt, "load"):
        for rec in rt.load(ctx)["runtimes"].values():
            if isinstance(rec, dict) and rec.get("adapter") == "cognac-package" and rec.get("path"):
                other = Path(rec["path"]) / "bin"
                if other != root and other.is_absolute() and not str(other).startswith("\\\\") and other.is_dir():
                    yield other
    project = root.parent.parent
    if project.parent != project and project.name.lower().startswith("cognac"):
        for folder in sorted(project.parent.glob("LarpMoreBetter-*/bin"), reverse=True)[:4]:
            if folder.is_dir() and folder.resolve() == folder:
                yield folder


def local_candidates(folders, key):
    item = CATALOG[key]
    for folder in folders:
        for sub in ([item["folder"], "streamline"] if key == "dlss" else [item["folder"]]):
            with contextlib.suppress(OSError, Error):
                candidate = within(folder, sub)
                if all(within(candidate, f["path"]).is_file() and
                       (not f.get("bytes") or within(candidate, f["path"]).stat().st_size == f["bytes"])
                       for f in item["files"] if not f.get("debug")):
                    yield candidate


def model_sources(ctx, root, key):
    """Bounded lookup in explicit library, import and build locations. Never walk an entire drive."""
    item = IMPORTS[key]
    folders = list(known_folders(ctx, root))
    folders += [root.parent / "components", root.parent.parent / "components"]
    for name in ("APPDATA", "LOCALAPPDATA"):
        if os.environ.get(name):
            home = Path(os.environ[name])
            folders.extend(home / "app.skuza.vodka" / suffix for suffix in ("bin", "runtime/bin", "components"))
    for home in [Path.home() / "Downloads", root.parent.parent, root.parent.parent.parent]:
        if home.parent != home or home.drive == root.drive:
            folders.append(home / "openNR/build/compat-fp16-310.9.16")
            if home.name.lower() == "downloads":
                folders.extend([home, home / "Cognac", home / "openNR-main/build/compat-fp16-310.9.16"])
    for folder in dict.fromkeys(folders):
        if not folder.is_absolute() or str(folder).startswith("\\\\") or not folder.is_dir():
            continue
        for sub in dict.fromkeys([item["folder"], "dlss", "dlss-nr-compat", "streamline", "."]):
            yield folder / sub / item["file"]
    if item.get("system"):
        path = lurking(Path(item["system"]), item["file"])
        if path:
            yield path
    if key == "nr" and os.environ.get("ProgramData"):
        path = lurking(Path(os.environ["ProgramData"]) / "NVIDIA/NGX/models/dlssnr", item["file"])
        if path:
            yield path


def find_import(ctx, root, key, temp):
    item = IMPORTS[key]
    target = root / item["folder"] / item["file"]
    rejected = []
    for path in dict.fromkeys(model_sources(ctx, root, key)):
        try:
            if path == target or not path.is_file() or path.is_symlink() or path.resolve() != path.absolute():
                continue
            if item["size"] and path.stat().st_size != item["size"]:
                continue
            # The original and compat libraries share their filename. Skip the other model.
            if item["sha"] and (path.stat().st_size > 1 << 30 or sha(path) != item["sha"]):
                rejected.append(path.name)
                continue
            with tempfile.TemporaryDirectory(dir=temp) as candidate:
                files, record = stage(key, Path(candidate), path)
                rel, verified = files[0]
                if item.get("signer") and item["sha"]:
                    sig = signed(verified, fresh=True)
                    if sig["state"] != "valid" or sig["signer"] != item["signer"]:
                        rejected.append(path.name)
                        continue
                if item.get("accept") == "signature" and not judged(item, verified, path.name)[1].get("named"):
                    rejected.append(path.name)
                    continue
                out = temp / item["file"]
                os.replace(verified, out)
                return [(rel, out)], record
        except (Error, OSError):
            rejected.append(path.name)
    if rejected:
        raise Error(f"{item['title']} · Copies found failed to pass version or signature verification.")
    return None


def obtain_model(ctx, root, key, temp, report=None):
    """Prefer verified local copies. Recheck the cached package and extracted file independently."""
    try:
        local = find_import(ctx, root, key, temp)
    except Error:
        local = None  # A wrong version in Downloads must not block a verified download.
    if local:
        return local
    if not hasattr(ctx, "transfers"):
        raise Error("For automatic installation, restart the launcher with a queue of downloads.")
    item, spec = IMPORTS[key], model_spec(key)
    task = ctx.transfers.add(spec, 1)
    package = ctx.transfers.wait(task, progress=report)
    if package.stat().st_size != spec["size"] or sha(package) != spec["id"]:
        raise Error("The package has changed. Reload.")
    raw = temp / "input"
    raw.mkdir()
    source = raw / item["file"]
    expected = MODEL_PACKAGES[key].get("unpacked")
    if expected:
        with zipfile.ZipFile(package) as archive:
            entries = archive.infolist()
            if len(entries) != 1 or entries[0].filename != source.name or entries[0].file_size != expected:
                raise Error("Incorrect composition of the model archive.")
            with archive.open(entries[0]) as stream, source.open("xb") as output:
                shutil.copyfileobj(stream, output, 1 << 20)
    else:
        shutil.copyfile(package, source)
    files, record = stage(key, temp, source)
    target = files[0][1]
    if record:
        if record["sha"] != spec["id"] or not judged(item, target)[1]["named"]:
            raise Error("I couldn’t confirm the version Frame Warp.")
    elif item.get("signer"):
        sig = signed(target, fresh=True)
        if sig["state"] != "valid" or sig["signer"] != item["signer"]:
            raise Error("Could not confirm the signature NVIDIA.")
    return files, record


def model_plan(ctx, info, scope):
    if scope in IMPORTS:
        return [scope]
    if scope not in ("all", "compatible", "missing"):
        return []
    features = set(info.get("features") or [])
    values = info.get("values", {})
    want_nr = "neural-rendering" in features and (scope != "missing" or values.get("neural") == "1")
    want_warp = "frame-warp" in features and (scope != "missing" or values.get("frame_warp") == "1")
    if not (want_nr or want_warp):
        return []
    cards = experimental(ctx)
    keys = []
    if want_nr and cards["neural"].get("backend") in ("nr", "nr-compat"):
        keys.append(cards["neural"]["backend"])
    if want_warp and cards["frame_warp"]["files"][0]["mine"]:
        keys.append("latewarp")
    return keys


def install_model(ctx, root, key, temp, report=None, repair=False):
    before = held(root, key, fresh=True)
    if before["state"] == "ok":
        return False
    if before["state"] != "missing" and not (repair and before["state"] == "changed"):
        raise Error("File changed «Restore» module-line.")
    files, record = obtain_model(ctx, root, key, temp, report)
    with changing(ctx, root) as backup:
        now = held(root, key, fresh=True)
        if (now["state"], now["found"]) != (before["state"], before["found"]):
            raise Error("The file changed during the download.")
        commit(root, files, backup)
        note(root, key, record)
    invalidate(ctx)
    return True


def commit_packages(ctx, root, keys, files, replace=False):
    if not files:
        return
    with changing(ctx, root) as backup:
        previous = {}
        for rel, src in files:
            path = within(root, rel)
            old = sha(path) if path.exists() else None
            if old != sha(src):
                if old is not None and not replace:
                    raise Error("The modified file is saved without replacement «Restore» for " + str(rel))
                previous[str(rel)] = old
        if previous:
            meta = str(backup / "transaction.json")
            tx = dict(keys=keys, time=time.time(), previous=previous, state="pending")
            common.write_json_file(meta, tx)
            commit(root, files, backup)
            common.write_json_file(meta, dict(tx, state="installed"))
    invalidate(ctx)


def auto_setup(ctx, root, scope, progress, repair=False):
    """One background task. Prepare packages independently and commit the verified, complete groups together."""
    with operation(ctx, progress.job_id):
        if root != base(ctx):
            raise Error("Active assembly has changed.")
        info = runtime_info(ctx)
        compatible = supported_keys(info)
        required_now = set(required(ctx, info))
        models = model_plan(ctx, info, scope)
        if scope in IMPORTS:
            plan = resolve(["agi", "sdl", "dlss"]) if "dlss" in compatible else []
        elif scope == "all":
            plan = resolve(CATALOG)
        elif scope == "compatible":
            plan = resolve(k for k in CATALOG if k in compatible)
        elif scope == "missing":
            plan = resolve(required_now)
        else:
            plan = resolve([scope]) if scope in compatible else [scope]
        auto = scope in ("compatible", "all", "missing")
        installable = compatible - ({"int8", "mfg"} - required_now if auto else set())
        if auto and scope != "missing" and ampere_fg(ctx, info):
            installable.add("mfg")
        ready, installed, saved, errors = set(), [], [], []
        local = list(known_folders(ctx, root))
        with staging(root) as tmp:
            queue, staged, pending = ctx.transfers, {}, {}
            targets = {}
            total = len(plan) + len(models)
            progress(0, total, "Search for proven components")
            for key in plan:
                progress.check()
                row = inspect(root, key)
                if row["ok"] and (auto or scope != key):
                    ready.add(key)
                    continue
                if key not in installable and stored(ctx, key):
                    continue
                if row["changed"] and (auto or key != scope or not repair):
                    errors.append(row["title"] + " · Modified files are missing")
                    continue
                dest = Path(tmp) / key
                dest.mkdir()
                targets[key] = dest
                if key in installable:
                    library = library_path(ctx, key)
                    for source in local_candidates([library, *local], key):
                        if source == root / CATALOG[key]["folder"]:
                            continue
                        try:
                            staged[key] = prepare(key, dest, source)
                            break
                        except (OSError, Error):
                            continue
                if key not in staged:
                    pending[key] = [queue.add(spec, 1 if key in installable else 0)
                                    for spec in ctx.module("transfers").sources(CATALOG, [key])]
            files = []
            for done, key in enumerate(plan):
                progress.check()
                if key not in targets:
                    continue
                item = CATALOG[key]
                try:
                    if key not in staged:
                        def report(value, size, speed, eta):
                            status = f" · {min(100, int(value * 100 / size))}%" if size else ""
                            progress(done, total, item["title"] + status)
                        progress(done, total, item["title"])
                        packages = {r["id"]: queue.wait(r, progress=report) for r in pending[key]}
                        staged[key] = prepare(key, targets[key], packages=packages)
                    if key not in installable:
                        library_install(ctx, key, staged[key], packages)
                        saved.append(key)
                    elif all(dep in ready for dep in item.get("dependencies", [])):
                        files.extend(staged[key])
                        installed.append(key)
                        ready.add(key)
                    else:
                        errors.append(item["title"] + " · no proven dependency")
                except (Error, OSError, ValueError, KeyError, zipfile.BadZipFile) as err:
                    errors.append(item["title"] + " · " + str(err)[:170])
            progress(len(plan), total, "Installation of verified files")
            # Verify again while about to write. The user may have switched builds or started a game.
            if base(ctx) != root or not set(installed) <= supported_keys(runtime_info(ctx)):
                raise Error("The assembly changed during booting. The packages are saved in cache.")
            for k in installed:
                if any(dep not in installed and not inspect(root, dep)["ok"] for dep in CATALOG[k].get("dependencies", [])):
                    raise Error("Dependencies have changed. Reset.")
            commit_packages(ctx, root, installed, files, replace=repair and not auto)
            imported_keys = []
            for index, key in enumerate(models, len(plan)):
                progress.check()
                title = IMPORTS[key]["title"]
                progress(index, total, "Checking " + title)

                def model_progress(value, size, speed, eta):
                    progress.check()
                    pct = int(value * 100 / size) if size else 0
                    progress(index, total, f"{title} · {pct}% · {value / 1048576:.1f} MB")
                try:
                    folder = Path(tmp) / key
                    folder.mkdir()
                    if install_model(ctx, root, key, folder, model_progress, repair and key == scope):
                        imported_keys.append(key)
                except (Error, OSError, ValueError, zipfile.BadZipFile) as err:
                    errors.append(title + " · " + str(err)[:170])
            progress(total, total, "Verification completed")
            if errors:
                raise Error("Packages installed: " + str(len(installed) + len(imported_keys)) + ". " + " · ".join(errors))
            return dict(installed=installed, cached=saved, imported=imported_keys, not_found=[])


def begin_setup(ctx, root, scope, repair=False, enable=False):
    if not hasattr(ctx, "transfers"):
        raise Error("The queue is unavailable.", status=409)
    ctx.require_no_game("set up")
    def run(p):
        result = auto_setup(ctx, root, scope, p, repair)
        if enable:
            p.check()
            control = "frame_warp" if scope == "latewarp" else "neural"
            toggle(ctx, dict(id=scope, root=str(root), control=control, enabled=True), p.job_id)
            result["enabled"] = control
        return result
    return ctx.jobs.start(SETUP_JOB, run, title="Installation of components")


def setup(ctx, body):
    if not ctx.can_run or ctx.isolated:
        raise Error("Installation not available in viewing mode.", status=409)
    root = base(ctx)
    if not root or not root.is_dir() or str(root) != body.get("root"):
        raise Error("Check the active build and update the list.", status=409)
    scope = common.arg_str(body, "id", max_len=16)
    if scope == "auto":
        enabled = common.arg_bool(body, "enabled")
        ctx.update_json("components-auto", {}, lambda old: {**(old if isinstance(old, dict) else {}), str(root): enabled})
        return {"auto": enabled}
    if scope not in (*CATALOG, *IMPORTS, "all", "compatible", "missing"):
        raise Error("Unknown component.")
    if scope in CATALOG and inspect(root, scope)["changed"] and body.get("repair") is not True:
        raise Error("Confirm the replacement of the modified file.")
    return {"job": begin_setup(ctx, root, scope, body.get("repair") is True,
                               scope in IMPORTS and body.get("enable") is True)}


def on_queue_ready(ctx):
    if not hasattr(ctx, "read_json"):
        return
    root = base(ctx)
    if not (root and root.is_dir() and auto_enabled(ctx, root)) or ctx.jobs.running():
        return
    try:
        info = runtime_info(ctx)
        if not info or not (root.parent / "cognac-runtime.json").is_file():
            return
        needed = required(ctx, info)
        if (any(inspect(root, key)["missing"] for key in needed if key in supported_keys(info))
                or any(held(root, key)["state"] == "missing" for key in model_plan(ctx, info, "missing"))):
            begin_setup(ctx, root, "missing")
    except (Error, OSError) as e:
        ctx.bus.publish("transfer", {"kind": "warn", "text": str(e)})


def install(ctx, body):
    key = common.arg_str(body,"id",max_len=16)
    with operation(ctx):
        root = base(ctx)
        if not root or not root.is_dir() or key not in (*CATALOG,"missing"):
            raise Error("Select the installed assembly Cognac.")
        if key in ("xess", "rr", "sl", "int8", "mfg", "dlss", "fsr") and key not in supported_keys(runtime_info(ctx)):
            raise Error("This build doesn’t support the component. It’s only available for cache download.")
        source = None
        if body.get("import"):
            if key == "missing":
                raise Error("Select one component.")
            folder = ctx.pick_folder("Component file folder")
            if not folder:
                return listing(ctx)
            source = Path(folder)
        need=required(ctx) if key=="missing" else resolve([key])
        keys=[k for k in need if k==key or not inspect(root,k)["ok"]]
        if key=="missing" and any(inspect(root,k)["changed"] for k in keys):
            raise Error("Modified files are detected. Select the recovery of the desired library separately.")
        if source and len(keys)>1:
            raise Error("Set up dependencies first: "+", ".join(keys[:-1]))
        packages=None
        if not source and hasattr(ctx,"transfers"):
            jobs=[ctx.transfers.add(spec,1) for spec in ctx.module("transfers").sources(CATALOG,keys)]
            packages={r["id"]:ctx.transfers.wait(r) for r in jobs}
        with staging(root) as tmp:
            files = []
            for k in keys:
                stage = Path(tmp)/k
                stage.mkdir()
                files.extend(prepare(k, stage, source, packages))
            if not files:
                return listing(ctx)
            commit_packages(ctx, root, keys, files, replace=key != "missing")
        return listing(ctx)


def folder(ctx, body):
    root = base(ctx)
    key = body.get("id")
    if not root or (key and key not in CATALOG):
        raise Error("Folder inaccessible.")
    return ctx.open_folder(str(within(root, CATALOG[key]["folder"] if key else "")))


# Optional rendering models use pinned downloads or verified manual imports.
RTX = ("rtx20", "rtx30", "rtx40", "rtx50")
NR_ROWS = (("rtx50", "GeForce RTX 50"), ("rtx40", "GeForce RTX 40"), ("rtx30", "GeForce RTX 30"),
           ("rtx20", "GeForce RTX 20"), ("other", "Other graphics cards"))
UNVERIFIED = "untested"
SWITCH = ("Activated by a separate switch «{0}» page «Graphics», group «Experimental features». "
          "This page changes nothing by itself.")
SIGNATURE = ("Windows verifies Authenticode signatures offline. The launcher checks NVIDIA file sizes and "
             "SHA-256 hashes. The unsigned openNR build is verified by its pinned SHA-256 hash.")
UNNAMED = ("The launcher cannot confirm the library type because the signed file metadata does not mention Frame Warp, latewarp or Reflex.")
NOWHERE = dict(state="unknown", found=None, why=None, named=None, lines=[])     # a file's place when no build is chosen
# The first words of the runtime's own lines "frame warp ..." and "neural ..." (runtime-next larp-gpu cognac.rs): what
# each means, and whether it is a refusal. Any other line is shown as written; "not there" in it is taken as one.
LOG_WORDS = (("not there: switched off", "The function was turned off in the settings", "note"),
             ("not there: refused", "The function was turned on, but the runtime did not start it", "warn"),
             ("available: asked for", "The function was turned on, and at launch everything necessary for it was found", "note"),
             ("available: initialised", "function was included, runtime created it", "note"),
             ("available: working", "function", "note"))
# Refusals whose cause is known, by the words of the runtime's line: what to tell the player beside the line itself.
LOG_CAUSES = (("opennr init failed (0xbad00002)",
               "Reason: runtime City before 1.4.0.5 I called the library so that it refused to do anything RTX 30/40. "
               "Files intact, no reinstallation required."),)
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
        return {}, "equipment section not loaded"
    try:
        found = hardware.pc(ctx)
    except Exception as err:   # another module's failure must not take this page with it
        return {}, type(err).__name__+": "+str(err)
    return (found, None) if isinstance(found, dict) else ({}, "Equipment section did not respond")


def signed(path, fresh=False):
    """authenticode.signature of a file, kept while the file looks unchanged (Windows hashes all of it: a second for
    254 MB); "Check it out" asks anew."""
    st = path.stat()
    token = (str(path), st.st_size, st.st_mtime_ns, st.st_ino)
    if fresh or token not in SIGNED:
        if len(SIGNED) > 64:
            SIGNED.clear()
        SIGNED[token] = authenticode.signature(path)
    return SIGNED[token]


def city_fg_ready(root, key):
    """Validate the catalogue entry in the active bin, including every runtime dependency."""
    return all(inspect(Path(root) / "bin", k)["ok"] for k in resolve([key]))


def city_warp_hash(root, fresh=False):
    """Use the launcher's NVIDIA signer check and bind it to the very bytes City will open."""
    folder = Path(root) / "bin"
    have = held(folder, "latewarp", fresh)
    if have["state"] == "ok" and have["named"] and not (folder / IMPORTS["latewarp"]["file"]).exists():
        return have["found"]
    return None


def city_neural_problem(root, card):
    """Validate the model for the actual adapter. City repeats this check before use."""
    if card.get("class") not in ("rtx30", "rtx40", "rtx50"):
        return None
    if card.get("class_source") != "nvml" or not card.get("architecture"):
        return "First, define the graphics card architecture in your PC settings."
    key = "nr" if card["class"] == "rtx50" else "nr-compat"
    item = IMPORTS[key]
    for fact_row in [system_fact(item), driver_fact(item, card.get("driver"))]:
        if fact_row["state"] == "warn":
            return fact_row["text"]
    folder = Path(root) / "bin"
    try:
        file = within(folder, Path(item["folder"]) / item["file"])
        if not file.is_file():
            return None
        if held(folder, key)["state"] != "ok":
            return "Size or SHA-256 model DLSS 5 not matching the catalogue."
        if key == "nr-compat":
            return None
        signature = signed(file)
        if signature["state"] != "valid" or signature["signer"] != item["signer"]:
            return "Signed NVIDIA model DLSS 5 not confirmed."
    except (OSError, Error):
        return "Testing of the model DLSS 5 missed."
    return None


def signature_line(item, mark):
    """What the row of a file says of its signature when its entry names who signs it."""
    if mark["state"] == "valid" and mark["signer"] == item["signer"]:
        return f"Signed NVIDIA real ({mark['signer']})."
    if mark["state"] == "valid":
        return f"The signature is valid but signed «{mark['signer'] or 'name unread'}», not «{item['signer']}»."
    if mark["state"] == "unavailable":
        return "Signature unverified: " + mark["detail"] + "."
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
                     if names.get(k)) or "There is no version resource"
    words = " ".join(names.values()).casefold()
    found = dict(signature=mark, said=said, named=any(m in words for m in item["markers"]))
    if kind["machine"] != "x64" or not kind["dll"]:
        what = "program Windows" if not kind["machine"] else kind["machine"] + (", DLL" if kind["dll"] else ", EXE")
        return f"That’s not it 64-rank-library DLL ({what})", found
    if mark["state"] != "valid":
        return mark["detail"], found
    if mark["signer"] != item["signer"]:
        return f"file signed «{mark['signer'] or 'name unread'}», You need a signature «{item['signer']}»", found
    if re.fullmatch(r"nvngx_\w+\.dll", name.casefold()) and name.casefold() != item["file"]:
        return f"This is another library NVIDIA NGX ({name})", found
    own = [names.get(k, "").strip().casefold() for k in ("OriginalFilename", "InternalName")]
    if not found["named"] and (any(o.casefold() in words for o in item["others"])
                               or any(n.endswith(".dll") and n != item["file"].casefold() for n in own)):
        return f"This is another library NVIDIA ({said})", found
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
    """Keeps (None: forgets) what was imported under `key`, so that "Check it out" can say whether the file is still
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
             "Resource version: " + found["said"] + ".",
             f"Imports haven’t changed{stamp(was.get('when'))}: SHA-256 same." if was.get("sha") == value else
             "Modified after importation: SHA-256 different." if was else
             "No import record. The file was installed outside the launcher."]
    return dict(state="changed" if why else "ok", found=value, why=why, named=found["named"], lines=lines)


def stage(key, temp, source):
    """The player's file copied into the staging folder and checked there: only the pinned file is accepted (by its
    size, where one is pinned, and its SHA-256), or, for an entry without a pin, a file that `judged` takes by its
    signature; a refusal says why. ([(its place under bin, the copy)], what to remember of it or None)."""
    item = IMPORTS[key]
    if not source.is_file():
        raise Error("File not found: " + source.name)
    size = source.stat().st_size
    if item["size"] and size != item["size"]:
        raise Error(f"File rejected: its size {spaced(size)} byte, and fixed size «{item['title']}» — "
                    f"{spaced(item['size'])} byte. The file is incomplete (downloading or copying is interrupted) or "
                    "version.")
    if not 0 < size <= item.get("limit", 1 << 30):
        raise Error(f"File rejected: its size {spaced(size)} byte, it’s not {item['file']}.")
    out = temp/item["file"]
    shutil.copyfile(source, out)
    with out.open("rb+") as f:          # on the disk before it is judged and put in place
        os.fsync(f.fileno())
    found = sha(out)
    if item.get("accept") == "signature":
        why, facts = judged(item, out, source.name)
        if why:
            raise Error(f"File rejected: {why}. «{item['title']}» accepted only 64-discharge DLL s "
                        f"valid Authenticode «{item['signer']}».")
        return [(Path(item["folder"])/item["file"], out)], dict(
            sha=found, size=size, signer=facts["signature"]["signer"], said=facts["said"], picked=source.name,
            when=int(time.time()))
    if found != item["sha"]:
        other = next((v["title"] for v in IMPORTS.values() if v["sha"] == found), None)
        raise Error(f"File rejected: his SHA-256 begin {found[:16]}, fixed SHA-256 «{item['title']}» — "
                    f"s {item['sha'][:16]}. " + (f"It’s «{other}»: Import this file through its matching entry." if other else
                                                 "Only this version is accepted: another, incomplete or modified file "
                                                 "launcher fails to install."))
    return [(Path(item["folder"])/item["file"], out)], None


def bring(ctx, body):
    """Import of a file the player already has: picked in the system's dialog, staged, checked, then put in its
    folder with a backup of what it replaces (commit). Automatic mode also supports pinned downloads."""
    key = common.arg_str(body,"id",max_len=16)
    if key not in IMPORTS:
        raise Error("There is no such component for imports.", status=404)
    with operation(ctx):
        root = base(ctx)
        if not root or not root.is_dir():
            raise Error("Select the installed assembly Cognac.")
        if str(root) != body.get("root", str(root)):
            raise Error("Assembly changed. Update the list.")
        if body.get("auto") is True:
            with staging(root) as tmp:
                install_model(ctx, root, key, Path(tmp))
            return dict(experimental(ctx), imported=key)
        chosen = ctx.pick_file(IMPORTS[key]["title"]+": "+IMPORTS[key]["file"], "",
                               (("Libraries DLL", "*.dll"), ("All files", "*.*")))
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
        raise Error("There is no such component for imports.", status=404)
    if body.get("confirm") is not True:
        raise Error("Deletion not confirmed.")
    with operation(ctx):
        root = base(ctx)
        if not root or not root.is_dir():
            raise Error("Select the installed assembly Cognac.")
        if str(root) != body.get("root", str(root)):
            raise Error("Assembly changed. Update the list.")
        rel = Path(IMPORTS[key]["folder"])/IMPORTS[key]["file"]
        target = within(root, rel)
        if not target.is_file():
            raise Error("File not installed: there is nothing to delete.", status=404)
        if runtime_info(ctx).get("values", {}).get("frame_warp" if key == "latewarp" else "neural") == "1":
            raise Error("Turn off the function first, then delete the library.")
        with changing(ctx, root, "remove") as backup:
            try:
                (backup/rel).parent.mkdir(parents=True, exist_ok=True)
                os.replace(target, backup/rel)
            except OSError as err:
                raise Error("Failed to move the file to backup. " + str(err)) from None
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
    spec = path + (f" · {spaced(item['size'])} byte" if item["size"] else "") + (
        " · SHA-256 " + item["sha"] if item["sha"] else f" · signature Authenticode «{item['signer']}»")
    return dict(id=key, title=item["title"], description=item["description"], note=item["note"],
                download_size=MODEL_PACKAGES[key]["size"],
                version=item["version"], path=path, sha=item["sha"], size=item["size"], spec=spec, tag=tag,
                mine=bool(tag) if mine is None else mine, **have)


def declares(pc, feature, name, unknown=None):
    """(whether the active runtime declares the feature, the card's line that says so). `unknown`: why this PC's
    account is not there at all (this_pc)."""
    runtime = pc.get("runtime") or {}
    if feature in (runtime.get("features") or []):
        return True, fact("runtime", "Active runtime", f"Announces function «{feature}»: {name} therein.", "ok")
    if unknown:
        return False, fact("runtime", "Active runtime", "No data: " + unknown + ".")
    if not runtime.get("active"):
        return False, fact("runtime", "Active runtime", "Not a package Cognac: He has no declared functions.")
    return False, fact("runtime", "Active runtime", f"Doesn’t declare a function «{feature}»: {name} Not in this runtime.")


def said(pc, feature, name):
    """The runtime's own line about the feature in the log of its last run, shown as written. Its first words are
    explained where they are the runtime's known ones (LOG_WORDS: "not there: switched off" is no refusal, "not
    there: refused" is one). In any other line only "not there", this runtime's words for a thing it could not use
    (backend/machine.py reads its other lines the same way), is taken as a refusal; nothing else is interpreted."""
    log = pc.get("log") or {}
    line, day = (log.get("features") or {}).get(feature), stamp(log.get("when"), " from ")
    if line:
        known = next((w for w in LOG_WORDS if str(line).casefold().startswith(w[0])), None)
        if known:
            cause = next((" " + text for words, text in LOG_CAUSES if words in str(line).casefold()), "")
            # A runtime that declares the scale calls openNR the way it asks: such a refusal is an older build's.
            old = cause and "neural-scale" in ((pc.get("runtime") or {}).get("features") or ())
            if old:
                cause += " In the installed version, this is fixed: start the game again."
            return fact("log", "Last launch", f"Log{day}: {known[1]}.{cause} The line of runtime: {line}",
                        "note" if old else known[2])
        return fact("log", "Last launch", f"Log{day}, rent-line: {line}",
                    "warn" if re.search(r"\bnot there\b", str(line), re.I) else "note")
    if log:
        return fact("log", "Last launch", f"No entry for {name} in the last session log{day}.")
    return fact("log", "Last launch", "There is no launch log: after launch with the enabled function, here will be "
                "rent-line.")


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
        where = "in the package: bin\\" + ("" if sub == "." else sub + "\\") + item["file"]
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
        places.append((f"in the NVIDIA NGX model folder: {models}", why, found["named"]))
    if not places:
        return fact("library", "Library", ("" if root else "Build Cognac unselected. ") + f"{item['file']} none "
                    "in the assembly, not in the NVIDIA NGX model folder. Press «Install and enable».", "warn" if root else "note"), False
    (where, why, named), more = places[0], "; ".join(p[0] for p in places[1:])
    text = f"Found {where}. " + (
        f"This file cannot be loaded by the runtime: {why}." if why else
        "Valid NVIDIA signature. The runtime will load this file." + ("" if named else " " + UNNAMED))
    return fact("library", "Library", text + (f" The runtime loads the first match. Another file was found {more}." if more else ""),
                "warn" if why else "ok" if named else "note"), not why      # not "fits" for what cannot be confirmed


def warp_card(root, pc, fresh=False, unknown=None):
    """Reflex 2 Frame Warp: what it is, the NVIDIA library it needs, whether the active
    runtime declares it and the card fits. Nothing is switched on here."""
    gpu = pc.get("adapter") or {}
    declared, runtime = declares(pc, "frame-warp", "Frame Warp", unknown)
    model, rtx = gpu.get("model") or gpu.get("name") or "Video card", gpu.get("class") in (*RTX, "rtx")
    other = bool(gpu) and not rtx and gpu.get("class") not in (None, "unknown")
    if rtx:
        card = fact("gpu", "Video card", model + ": GeForce RTX. According to the data NVIDIA any video card is suitable GeForce "
                    "RTX.", "ok")
    elif other:
        card = fact("gpu", "Video card", model + ": not GeForce RTX. According to the data NVIDIA for Frame Warp I need a video card "
                    "GeForce RTX.")
    else:
        card = fact("gpu", "Video card", model + ": unrecognized." if gpu else "Undefined.")
    key = next(iter(of("frame-warp")))
    have = held(root, key, fresh) if root else dict(NOWHERE)
    library, usable = warp_library(root, key, have, fresh)
    if "city-warp-direct" in ((pc.get("runtime") or {}).get("features") or []):
        usable = bool(root and city_warp_hash(root.parent))
        if not usable:
            library = fact("library", "Library", "City requires a verified library Frame Warp from NVIDIA in bin/dlss.", "warn")
    if library["state"] == "warn" and not usable and have["state"] in ("missing", "unknown") and not (declared and rtx):
        library["state"] = "note"               # nothing to fix where the feature cannot be used anyway
    pairs = "frame-warp-with-dlss-fg" in ((pc.get("runtime") or {}).get("features") or [])
    checks = [runtime, card, library,
              fact("fps", "Frequency", "NVIDIA recommend 70 FPS for good quality, when 20–30 FPS "
                   "Wait for artifacts at the edges of the frame."),
              fact("pairs", "Frame generation", "FSR and XeSS frame generation disable Frame Warp. "
                   "Support for DLSS Frame Generation is experimental. " + (
                       "This runtime supports the combination (frame-warp-with-dlss-fg)." if pairs else
                       "This runtime does not declare frame-warp-with-dlss-fg.")
                   + " Scaling needs to be enabled."),
              said(pc, "frame-warp", "Frame Warp")]
    warns = sum(c["state"] == "warn" for c in checks)
    ready = declared and rtx and usable and not warns
    state = (("ok", "Ready to enable") if ready else ("note", "No data") if unknown else
             ("note", "I need it GeForce RTX") if other else ("note", "No in active runtime") if not declared else
             ("note", "Video card undefined") if not rtx else ("warn", f"Check it out · {warns}") if warns else
             ("note", "Assembly not selected"))
    return dict(
        title="Reflex 2 Frame Warp", download=True, declared=declared, ready=ready, state=state[0], state_text=state[1],
        facts=["In City and Next library nvngx_latewarp.dll (NGX, function 15) adjusts the finished frame to the position of the camera.",
               "Automatic installation checks the SHA-256 hash and NVIDIA signature. You can also select the file manually."],
        files=[row(key, have, "For yours RTX installable" if rtx else None)], checks=checks,
        enable=(("The GPU, runtime and Frame Warp library are available. " if library["state"] == "ok" else
                 "The GPU and runtime are compatible. The launcher could not identify the signed file. "
                 "")
                + "The launcher does not know in advance whether Frame Warp will work on this PC. "
                  "Check Last launch after playing. " if ready else "")
        + SWITCH.format("Reflex 2 Frame Warp"),
        credit="The runtime code around the library (camera turn prediction, calibration, shear field) is adapted from "
               "VODKA v0.7.4 and tomk134/vodka-fw (Build 21), license GPL-3.0-or-later; calibrator "
               "chasmlol/reflex2-framewarp-reshade.")


def system_fact(item):
    kind = system()
    name = {"windows": "Windows", "wine": "Wine or Proton", "other": "Not Windows"}[kind]
    if not item["native_windows"]:
        return fact("system", "System", name + ": system requirement for this backend is not specified.")
    if kind == "windows":
        return fact("system", "System", "Windows: Come on, this backend needs a regular one Windows.", "ok")
    return fact("system", "System", name + ": This backend needs a regular one Windows, without Wine and Proton.", "warn")


def driver_fact(item, driver):
    number, need = driver_number(driver), driver_number(item["driver"])
    if not need:
        return fact("driver", "Driver NVIDIA", (str(driver) if driver else "Version undefined")
                    + ": Minimum version for this backend is not specified.")
    if not number:
        return fact("driver", "Driver NVIDIA", f"Version undefined ({driver or 'no data'}): needle "
                    f"{item['driver']} or newer.", "warn")
    if number < need:
        return fact("driver", "Driver NVIDIA", f"{driver}: older {item['driver']}. Update the driver NVIDIA.", "warn")
    return fact("driver", "Driver NVIDIA", f"{driver}: fits in {item['driver']} or newer.", "ok")


def library_fact(item, have, first=None):
    """The line about the library a card's backend needs. `first`: (title, state) of the file the runtime tries
    before it on this card when that one is imported (NVIDIA's signed original on RTX 20/30/40)."""
    path = "bin\\"+item["folder"]+"\\"+item["file"]
    tail = f" «{first[0]}» was imported. The runtime tries this file first." if first and first[1] == "ok" else ""
    if have["state"] == "ok":
        return fact("library", "Library", f"{path}: {item['version']}, SHA-256 matched." + tail, "ok")
    if have["state"] == "missing":
        return fact("library", "Library", path + ": No file. Press «Install and enable»."
                    + tail, "warn")
    if have["state"] == "changed":
        return fact("library", "Library", f"{path}: file (SHA-256 begin {have['found'][:16]}…, not with "
                    f"{item['sha'][:16]}…). His version is unknown to the launcher «Restore»." + tail,
                    "warn")
    if have["state"] == "link":
        return fact("library", "Library", path + ": This is where the link is, or the path leads out of the assembly "
                    "The launcher does not go: remove it and import the file.", "warn")
    return fact("library", "Library", "Build Cognac Not selected: there is no place to check the file.")


def neural_card(root, pc, fresh=False, unknown=None):
    """DLSS 5 Neural Rendering: the two files a player may import, which of them his card takes (by the architecture
    the driver reports, never by the model number alone), what else that needs on this PC, and the matrix. No
    combination is called working unless components.json lists it as verified."""
    gpu, entries = pc.get("adapter") or {}, of("neural-rendering")
    features = (pc.get("runtime") or {}).get("features") or []
    city = "city-nr-ngx" in features
    compat = city and "city-nr-compat" in features
    if city:
        entries = {"nr": dict(entries["nr"], tried_first=[], description=(
            "Model NVIDIA 310.9.16.0 for RTX 50. City Verifies its signature and driver support NGX."))}
        if compat:
            entries["nr-compat"] = dict(IMPORTS["nr-compat"], cards=["rtx30", "rtx40"])
    declared, runtime = declares(pc, "neural-rendering", "Neural Rendering", unknown)
    cls, model = gpu.get("class"), gpu.get("model") or gpu.get("name") or "Video card"
    if cls in RTX and gpu.get("class_source") == "nvml" and gpu.get("architecture"):
        mine = cls
        card = fact("gpu", "Video card", f"{model}: architecture {str(gpu['architecture']).capitalize()} data "
                    f"driver, line «{dict(NR_ROWS)[cls]}».", "ok")
    elif cls in (*RTX, "rtx"):
        mine = None
        card = fact("gpu", "Video card", model + ": Architecture not read from the driver NVIDIA. One room at a time "
                    "Backend model is not selected (RTX 5000 Ada — not RTX 50): update the data on the page «Setting up "
                    "PC».", "warn")
    elif not gpu or cls in (None, "unknown"):
        mine, card = None, fact("gpu", "Video card", model + ": unrecognized." if gpu else "Undefined.")
    else:
        mine, card = "other", fact("gpu", "Video card", model + ": not GeForce RTX, There’s no backend for her.")
    have = {k: held(root, k, fresh) if root else dict(NOWHERE) for k in entries}
    matrix = []
    for ident, label in NR_ROWS:
        key = next((k for k, v in entries.items() if ident in v["cards"]), None)
        item, first = entries.get(key), next((k for k, v in entries.items() if ident in v.get("tried_first", ())), None)
        matrix.append(dict(
            id=ident, label=label, backend=key, first=first, current=ident == mine,
            backend_text=(item["title"]+" → bin\\"+item["folder"] + (
                f". If imported «{entries[first]['title']}» (bin\\{entries[first]['folder']}), runtime "
                "tries this first." if first else "")) if item else "City does not support this GPU." if city else "Requires a GeForce RTX GPU.",
            driver="—" if not item else item["driver"]+" or newer" if item["driver"] else "Minimum version not specified",
            verified=bool(item) and ident in item["verified"],
            state_text="no backend" if not item else "tested" if ident in item["verified"] else UNVERIFIED))
    here = next((r for r in matrix if r["current"]), {})
    key, first = here.get("backend"), here.get("first")
    checks = [card]
    if key:
        checks += [system_fact(entries[key]), driver_fact(entries[key], gpu.get("driver")),
                   library_fact(entries[key], have[key], (entries[first]["title"], have[first]["state"]) if first else None)]
    if city and not key:
        checks.append(fact("model", "Model City", "I need it RTX 30, 40 or 50." if compat else "I need it RTX 50.", "warn"))
    checks += [runtime, said(pc, "neural-rendering", "Neural Rendering")]
    warns = sum(c["state"] == "warn" for c in checks)
    ready = bool(key) and declared and not warns and have[key]["state"] == "ok"
    state = (("ok", "Conditions met · " + here["state_text"]) if ready else
             ("note", "No data") if unknown else ("note", "I need it GeForce RTX") if mine == "other" else
             ("note", "No in active runtime") if not declared else ("warn", f"Check it out · {warns}") if warns else
             ("note", "Video card undefined") if not key else ("note", "Assembly not selected"))
    files = [row(k, have[k], "For this video card" if k == key else "Rantheim tries first" if k == first else None,
                 k == key) for k in entries]
    if city:
        for f in files:
            f["description"] = entries[f["id"]]["description"] if f["id"] == "nr" else (
                "Experimental assembly openNR for RTX 30 and 40. We need a driver 610.88 or newer.")
    return dict(
        title="DLSS 5 Neural Rendering", declared=declared, ready=ready, current=mine, backend=key,
        state=state[0], state_text=state[1],
        facts=["The model is selected by the architecture of the graphics card. Launcher checks local files, "
               "Then, if necessary, download the package and check it SHA-256.", SIGNATURE],
        signature=SIGNATURE, checks=checks, matrix=matrix,
        files=files,
        cost=("Freeze on RTX 3060, conclusion 2560×1440: 6 ms per frame at model resolution 25%, 16 pr 50%, "
              "52 pr 100%; videomemory 210–490 MB." if "neural-scale" in features else
              "There are no performance measurements for memory usage or frame time yet."),
        enable=("Choose DLSS Scaling to scale. Switch DLSS 5 available on this page and in the schedule."
                if city else SWITCH.format("DLSS 5 Neural Rendering")))


def experimental(ctx, fresh=False):
    """The cards of the experimental features: {root, pc {error, fixture, adapter}, frame_warp, neural}. Reads only;
    with `fresh` the imported files are hashed and their signatures judged anew ("Check it out")."""
    root, (pc, unknown) = base(ctx), this_pc(ctx)
    made_up = pc.get("fixture")
    label = str(made_up.get("title") or made_up.get("name") or "") if isinstance(made_up, dict) else ""
    return {"root": str(root or ""),
            "pc": {"error": unknown, "adapter": (pc.get("adapter") or {}).get("name"),
                   "fixture": None if made_up is None else
                   "Card hardware is test data, not this PC" + (": " + label if label else "") + "."},
            "frame_warp": warp_card(root, pc, fresh, unknown), "neural": neural_card(root, pc, fresh, unknown)}


def _updates(ctx):
    module = ctx.module("updates")
    if module is None:
        raise Error("The update module is not loaded.")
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
    return {("GET","/api/components/list"):lambda q: listing(ctx,q.get("fresh")=="1"),
            ("POST","/api/components/library"):lambda b: open_library(ctx,b),
            ("POST","/api/components/setup"):lambda b: setup(ctx,b),
            ("POST","/api/components/toggle"):lambda b: toggle(ctx,b),
            ("POST","/api/components/rollback"):lambda b: rollback(ctx,b),
            ("POST","/api/components/install"):lambda b: install(ctx,b),
            ("POST","/api/components/open"):lambda b: folder(ctx,b),
            ("GET","/api/components/experimental"):lambda q: experimental(ctx,common.arg_bool(q,"refresh",False)),
            ("POST","/api/components/import"):lambda b: bring(ctx,b),
            ("POST","/api/components/remove"):lambda b: remove(ctx,b),
            ("GET","/api/components/version"):lambda q: check(ctx),
            ("POST","/api/components/update"):lambda b: update(ctx,b)}
