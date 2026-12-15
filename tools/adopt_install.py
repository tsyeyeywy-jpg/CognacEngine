#!/usr/bin/env python3
"""Sets up a new Cognac runtime folder from an existing one, so the new build starts warm and the old one stays as it is.

    python -I tools/adopt_install.py --from D:\\CognacEngine-3060 --to D:\\CognacEngine-3060-Optimized\\runtime [--dry-run]
        [--no-saves] [--no-mods] [--no-components] [--no-cache] [--copy-cache] [--report FILE]

--to is a folder that already holds the new runtime package (bin\\Cognac.exe, cognac-runtime.json). Into it go, from
the existing installation:

    user files      user.env, user.ps1, controls.ini, options.ini, game-dir.txt, cognac-settings.json: copied
    data\\           saves and the game's settings: copied (the two installations then go their own ways), all or
                    nothing: into data.adopting first, which becomes data when every file of it matches. A new folder
                    that was played already keeps its own: two sets of saves are never mixed
    mods\\, profiles\\                          copied
    bin\\<component>  DLSS, D3D12 Agility, FSR, XeSS, Streamline, ... as installed there: copied
    cache\\          the translated shaders, the compiled pipelines' blobs and the converted images never change once
                    written (each is written under a temporary name and renamed): hard links, no space taken. The
                    lists the runtime appends to are copied. So is the store of decoded textures (cache\\dstorage, as a
                    rule 0.5 to 3.5 GB): the runtime writes into its two files in place, and a link would let one
                    installation damage the other's. A new folder that has a store keeps its own; on a drive with
                    little room it is left out, and the runtime decodes the textures again.

--from may also be a runtime 1.3.1.5 of the former name, VictoriaEngine (the folder `runtime` of its launcher). Of its
victoria-settings.json the new cognac-settings.json takes the values the new package starts with; the rest is named.

The existing installation is only read. Nothing that is already in the new folder is replaced, except the files the new
package ships as plain defaults and the old one has a user's version of (cognac-settings.json, options.ini,
controls.ini): those are kept beside it as <name>.shipped. Hard links need both folders on one NTFS drive; elsewhere the
cache is copied when --copy-cache says so, and left out otherwise. Standard library only.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import re
import shutil
import sys
import time
from pathlib import Path

USER_FILES = ("user.env", "user.ps1", "game-dir.txt")
DEFAULTED_FILES = ("cognac-settings.json", "options.ini", "controls.ini")
USER_DIRS = ("mods", "profiles")
# Folders below bin\ that components installed there (launcher\cognac\backend\components.json and the MFG tools).
COMPONENT_DIRS = ("D3D12", "dlss", "dlss-int8", "dlss-nr-compat", "fsr", "mfg", "streamline", "xess")
COMPONENT_FILES = ("SDL3.dll", "SDL3-LICENSE.txt", "msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll")
# cache\: written once under a temporary name and renamed (larp-pipeline cache.rs, pipeline\blobs.rs, loader windows.rs).
LINKED = ("shaders", "images")
BLOB_PREFIX = "blobs-"
# cache\pipelines: what the runtime appends to in place.
APPENDED = ("created-pipelines.bin", "created-shaders.bin", "drawn-pipelines.txt", "quad-pipelines.txt", "warm-bad.txt")
# cache\\dstorage (larp-hle modules\\dstorage\\store.rs), in the order they are copied. The index names places in the data:
# a data.bin without an index is an empty store to the runtime, an index without its data would not be one.
STORE = ("data.bin", "index.bin")
STORE_LEAVES_FREE = 6 << 30         # bytes: under this the launcher warns of a full drive


# A runtime of the former name (VictoriaEngine 1.3.1.5): its settings file has the keys of cognac-settings.json.
FORMER_SETTINGS = "victoria-settings.json"
STAGED = "data.adopting"


class Refused(Exception):
    """The two folders cannot be used (the text is for the user)."""


def sha256(path: Path) -> str:
    with open(path, "rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check(source: Path, target: Path) -> tuple[Path, Path]:
    source, target = source.resolve(), target.resolve()
    if not (source / "bin").is_dir() and (source / "runtime" / "bin").is_dir():
        source = source / "runtime"         # the launcher's folder was named: its runtime is meant
    if not (target / "bin").is_dir() and (target / "runtime" / "bin").is_dir():
        target = target / "runtime"
    if not (source / "bin").is_dir() or not ((source / "cognac-runtime.json").is_file() or (source / "cache").is_dir()
                                             or (source / "victoria-runtime.json").is_file()):
        raise Refused(f"{source} is not a Cognac installation (no bin, cognac-runtime.json or cache)")
    if not (target / "bin" / "Cognac.exe").is_file() or not (target / "cognac-runtime.json").is_file():
        raise Refused(f"{target} holds no Cognac runtime yet (bin\\Cognac.exe, cognac-runtime.json)")
    if source == target or source in target.parents or target in source.parents:
        raise Refused("the two installations must be separate folders")
    if game_runs(source):
        raise Refused("the game of the existing installation is running: end it first")
    return source, target


def game_runs(root: Path) -> bool:
    """Whether the game of this installation runs: it holds logs\\runtime.lock then (launch.ps1), and its saves, lists
    and caches may be half written at this moment."""
    try:
        with open(root / "logs" / "runtime.lock", "r+b"):
            return False
    except PermissionError:
        return True
    except OSError:
        return False


def links_possible(source: Path, target: Path) -> bool:
    return os.stat(source).st_dev == os.stat(target).st_dev


class Plan:
    """What would be done: (kind, source, target) with kind copy or link; made first, carried out after."""

    def __init__(self) -> None:
        self.steps: list[tuple[str, Path, Path]] = []
        self.kept: list[str] = []
        self.left_out: list[str] = []
        self.shipped: list[Path] = []
        self.texts: list[tuple[bytes, Path]] = []       # files written with what is said here
        self.staged: list[tuple[Path, Path]] = []       # folders that take their name when every file of them is right
        self.stores: list[tuple[Path, Path]] = []       # folders of decoded textures: two files that belong together
        self.refused: list[str] = []                    # settings of the former name that keep the new defaults

    def file(self, kind: str, source: Path, target: Path) -> None:
        if target.exists():
            self.kept.append(str(target))
        else:
            self.steps.append((kind, source, target))

    def tree(self, kind: str, source: Path, target: Path, fresh: bool = False) -> None:
        """Every file below source; with `fresh` also those target has already (a folder made anew)."""
        if not source.is_dir():
            return
        stack = [source]
        while stack:
            folder = stack.pop()
            with os.scandir(folder) as entries:
                for entry in entries:
                    if entry.is_symlink():
                        self.left_out.append(f"{entry.path} (a link)")
                    elif entry.is_dir():
                        stack.append(Path(entry.path))
                    elif not entry.name.endswith(".tmp") and not entry.name.startswith(".tmp-"):
                        path = Path(entry.path)
                        if fresh:
                            self.steps.append((kind, path, target / path.relative_to(source)))
                        else:
                            self.file(kind, path, target / path.relative_to(source))

    def totals(self) -> dict:
        result = {"copy": [0, 0], "link": [0, 0]}
        for kind, source, _target in self.steps:
            result[kind][0] += 1
            result[kind][1] += source.stat().st_size
        result["copy"][0] += len(STORE) * len(self.stores)
        result["copy"][1] += sum(self.store_bytes())
        return {kind: {"files": count, "bytes": size} for kind, (count, size) in result.items()}


    def store_bytes(self) -> list[int]:
        return [sum((source / name).stat().st_size for name in STORE) for source, _target in self.stores]

    def fit(self, free: int) -> None:
        """Leaves the decoded textures out when their copy would fill the drive: they are made again, the rest is not."""
        for store, size in list(zip(self.stores, self.store_bytes())):
            if self.totals()["copy"]["bytes"] + STORE_LEAVES_FREE > free:
                self.stores.remove(store)
                self.left_out.append(f"cache\\dstorage ({size / 1073741824:.1f} GB of decoded textures, and "
                                     f"{free / 1073741824:.1f} GB are free: the runtime makes them again)")


def allowed_values(target: Path) -> dict[str, list[str]]:
    """{key: [values]} of the new package's bin\\launch.ps1, which stops a start at any other value."""
    try:
        text = (target / "bin" / "launch.ps1").read_text(encoding="utf-8", errors="replace")
    except OSError:
        return {}
    table = re.search(r"\$allowed = @\{(.*?)\n\s*\}", text, re.S)
    return {key: values.split("|") for key, values in re.findall(r"(\w+)='([^']*)'", table.group(1))} if table else {}


def former_settings(plan: Plan, source: Path, target: Path) -> None:
    """The settings of a runtime of the former name: the new package's file with the player's values the new package
    starts with. A value it does not take keeps the new default and is named; a file the player never changed (its
    hash is in the old package's list) leaves the new defaults as they are."""
    if (target / "cognac-settings.json.shipped").is_file():
        plan.kept.append(str(target / "cognac-settings.json"))      # taken over before: the new folder's own by now
        return
    try:
        raw = (source / FORMER_SETTINGS).read_bytes()
        theirs = json.loads(raw.decode("utf-8-sig"))
        ours = json.loads((target / "cognac-settings.json").read_bytes().decode("utf-8-sig"))
        if not isinstance(theirs, dict) or not isinstance(ours, dict):
            raise ValueError("no settings in it")
    except (OSError, ValueError) as err:
        plan.left_out.append(f"{FORMER_SETTINGS} (cannot be read: {err}); the new defaults stay")
        return
    try:
        listed = (source / "SHA256SUMS.txt").read_text(encoding="utf-8", errors="replace")
    except OSError:
        listed = ""
    if re.search(rf"(?im)^{hashlib.sha256(raw).hexdigest()}[ \t]+\*?{re.escape(FORMER_SETTINGS)}\s*$", listed):
        plan.left_out.append(f"{FORMER_SETTINGS} (never changed since it was installed: the new defaults stay)")
        return
    allowed, merged, refused = allowed_values(target), dict(ours), []
    for key, value in theirs.items():
        if key in ours and isinstance(value, str) and value in allowed.get(key, ()):
            merged[key] = value
        elif value != ours.get(key):
            refused.append(f"{key}={value}")
    plan.refused = refused
    if refused:
        plan.left_out.append(f"{FORMER_SETTINGS}: " + ", ".join(refused) + " (the new runtime does not take it: its own "
                             "default stays)")
    if merged != ours:
        plan.shipped.append(target / "cognac-settings.json")
        plan.texts.append(((json.dumps(merged, indent=2, ensure_ascii=False) + "\n").encode("utf-8"),
                           target / "cognac-settings.json"))


def played(source: Path, target: Path) -> bool:
    """Whether target holds a save file that source does not hold just so: the new folder went its own way."""
    for path in target.rglob("*"):
        if path.is_file():
            other = source / path.relative_to(target)
            if not other.is_file() or other.stat().st_size != path.stat().st_size or sha256(other) != sha256(path):
                return True
    return False


def make_plan(source: Path, target: Path, saves=True, mods=True, components=True, cache=True, copy_cache=False) -> Plan:
    plan = Plan()
    for name in USER_FILES:
        if (source / name).is_file():
            plan.file("copy", source / name, target / name)
    for name in DEFAULTED_FILES:
        if not (source / name).is_file():
            continue
        if (target / name).is_file() and (target / (name + ".shipped")).is_file():
            plan.kept.append(str(target / name))        # taken over before: the new folder's own by now
        elif (target / name).is_file() and sha256(source / name) != sha256(target / name):
            plan.shipped.append(target / name)
            plan.steps.append(("copy", source / name, target / name))
        else:
            plan.file("copy", source / name, target / name)
    if (source / FORMER_SETTINGS).is_file() and not (source / "cognac-settings.json").is_file():
        former_settings(plan, source, target)
    if saves and (source / "data").is_dir():
        here = target / "data"
        if not any(path.is_file() for path in here.rglob("*")):
            plan.tree("copy", source / "data", target / STAGED, fresh=True)
            plan.staged.append((target / STAGED, here))
        elif played(source / "data", here):
            plan.left_out.append("data (the new folder has saves of its own: two sets of saves are never mixed; move "
                                 "its data folder away first to take the old one's again)")
        else:
            plan.tree("copy", source / "data", here)
    if mods:
        for name in USER_DIRS:
            plan.tree("copy", source / name, target / name)
    if components:
        for name in COMPONENT_DIRS:
            plan.tree("copy", source / "bin" / name, target / "bin" / name)
        for name in COMPONENT_FILES:
            if (source / "bin" / name).is_file():
                plan.file("copy", source / "bin" / name, target / "bin" / name)
    if cache and (source / "cache").is_dir():
        linked = links_possible(source, target)
        if not linked and not copy_cache:
            plan.left_out.append("cache (another drive: links are not possible; --copy-cache copies it)")
            return plan
        kind = "link" if linked else "copy"
        for name in LINKED:
            plan.tree(kind, source / "cache" / name, target / "cache" / name)
        pipelines = source / "cache" / "pipelines"
        if pipelines.is_dir():
            for entry in sorted(pipelines.iterdir()):
                into = target / "cache" / "pipelines" / entry.name
                if entry.is_dir() and entry.name.startswith(BLOB_PREFIX):
                    plan.tree(kind, entry, into)
                elif entry.is_file() and (entry.name in APPENDED or entry.suffix in (".txt", ".bin")):
                    plan.file("copy", entry, into)
        store, into = source / "cache" / "dstorage", target / "cache" / "dstorage"
        if (into / STORE[-1]).exists():
            plan.kept.append(str(into))
        elif all((store / name).is_file() for name in STORE):
            plan.stores.append((store, into))
    return plan


def copy_store(source: Path, target: Path, tick=None) -> str | None:
    """Copies a store of decoded textures: both files whole under other names first, then data.bin and last index.bin
    take theirs. Returns what went wrong (then target has no store), None when all is well. `tick()` is called after
    every few megabytes; what it raises ends the copy."""
    parts = [target / (name + ".adopt-part") for name in STORE]
    try:
        target.mkdir(parents=True, exist_ok=True)
        with open(source / STORE[0], "rb") as data, open(source / STORE[1], "rb") as index:
            def state() -> list:
                return [(s.st_size, s.st_mtime_ns) for s in (os.fstat(f.fileno()) for f in (data, index))]

            before = state()
            for stream, part in zip((data, index), parts):
                with open(part, "wb") as out:
                    while chunk := stream.read(8 << 20):
                        out.write(chunk)
                        if tick is not None:
                            tick()
            if state() != before or [part.stat().st_size for part in parts] != [size for size, _time in before]:
                return f"{source}: changed while it was copied (the game of the existing installation ran): left out"
        for part, name in zip(parts, STORE):
            os.replace(part, target / name)
    except OSError as err:
        return f"{source}: {err.strerror or err}"
    finally:
        for part in parts:
            try:
                part.unlink(missing_ok=True)
            except OSError:
                pass
    return None


def carry_out(plan: Plan, workers: int = 8, say=print, progress=None) -> dict:
    """Does the steps. Returns {failed: [...], made: n}. A link that cannot be made is copied instead. `progress` (done,
    total, None) is called from time to time; what it raises ends the work (what is copied already stays, and the next
    run goes on from there: no file has its name before it is whole)."""
    for staged, _final in plan.staged:
        shutil.rmtree(staged, ignore_errors=True)       # of a run cut short: made anew from the installation
    for path in plan.shipped:
        shutil.copy2(path, path.with_name(path.name + ".shipped"))
    for data, path in plan.texts:
        part = path.with_name(path.name + ".adopt-part")
        with open(part, "wb") as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(part, path)
    folders = sorted({target.parent for _kind, _source, target in plan.steps})
    for folder in folders:
        folder.mkdir(parents=True, exist_ok=True)
    failed: list[str] = []
    copied_instead = 0

    def one(step) -> str | None:
        kind, source, target = step
        try:
            if kind == "link":
                try:
                    os.link(source, target)
                    return None
                except OSError:
                    shutil.copy2(source, target)
                    return "copied"
            part = target.with_name(target.name + ".adopt-part")     # a copy cut short never has the file's name
            shutil.copy2(source, part)
            if os.path.getsize(source) != os.path.getsize(part):
                raise OSError("the copy has another size")
            if STAGED in target.parts:          # saves: on the disk before anything says they are taken over
                with open(part, "r+b") as stream:
                    os.fsync(stream.fileno())
            os.replace(part, target)
        except OSError as err:
            return f"{source}: {err.strerror or err}"
        return None

    done, shown = 0, time.monotonic()
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        for answer in pool.map(one, plan.steps, chunksize=256):
            done += 1
            if answer == "copied":
                copied_instead += 1
            elif answer:
                failed.append(answer)
            if progress is not None and not done % 16:
                try:
                    progress(done, len(plan.steps), None)
                except BaseException:
                    pool.shutdown(wait=True, cancel_futures=True)
                    raise
            if time.monotonic() - shown > 5:
                shown = time.monotonic()
                say(f"  {done} of {len(plan.steps)}")
    made = done - len(failed)
    for source, target in plan.stores:
        problem = copy_store(source, target, (lambda: progress(done, len(plan.steps), None)) if progress else None)
        if problem:
            failed.append(problem)
        else:
            made += len(STORE)
    return {"made": made, "failed": failed, "copied_instead_of_linked": copied_instead}


def verify(plan: Plan, sample: int = 400) -> list[str]:
    """Problems found afterwards: every copied file under 64 MB by hash when it is a user's, a sample of the links by
    identity (the same file), everything by existence and size."""
    problems = []
    links = [step for step in plan.steps if step[0] == "link"]
    stride = max(1, len(links) // sample)
    for index, (kind, source, target) in enumerate(plan.steps):
        try:
            if os.path.getsize(target) != os.path.getsize(source):
                problems.append(f"{target}: another size")
            elif kind == "copy" and target.stat().st_size < 64 << 20 and sha256(source) != sha256(target):
                problems.append(f"{target}: another content")
        except OSError as err:
            problems.append(f"{target}: {err.strerror or err}")
    for kind, source, target in links[::stride]:
        if not os.path.samefile(source, target) and sha256(source) != sha256(target):
            problems.append(f"{target}: neither the same file nor the same content")
    return problems


def finish(plan: Plan, problems: list[str]) -> list[str]:
    """Gives the staged folders their names, each only when nothing in it failed. Returns what is wrong with them."""
    out, failed = [], {line.partition(": ")[0] for line in problems}
    for staged, final in plan.staged:
        if failed and any(not failed.isdisjoint(map(str, (path, *path.parents)))
                          for _kind, source, target in plan.steps if staged in target.parents for path in (source, target)):
            out.append(f"{final}: not made, for the reasons above. The old installation is as it was: run this again")
            continue
        try:
            if final.is_dir():          # folders without a file in them: checked when the plan was made
                for folder in sorted((p for p in final.rglob("*") if p.is_dir()), key=lambda p: -len(p.parts)):
                    folder.rmdir()
                final.rmdir()
            if staged.is_dir():
                os.replace(staged, final)
        except OSError as err:
            out.append(f"{final}: {err.strerror or err}. The copy is whole in {staged}: give it the name data")
    return out


def take_over(plan: Plan, source: Path, say=print, progress=None) -> dict:
    """The whole work of a plan: the steps, the check, the names. Returns {made, copied_instead_of_linked, problems}.
    With a problem the saves may be left out (finish): the existing installation is as it was, and another run goes on
    from there. The launcher's card does the same (launcher\\cognac\\backend\\install.py)."""
    result = carry_out(plan, say=say, progress=progress)
    problems = result["failed"] + verify(plan)
    if game_runs(source):
        problems.append(f"{source}: its game was started while this ran: end it and run this again")
    problems += finish(plan, problems)
    return {"made": result["made"], "copied_instead_of_linked": result["copied_instead_of_linked"], "problems": problems}


def main(argv=None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--from", dest="source", type=Path, required=True)
    parser.add_argument("--to", dest="target", type=Path, required=True)
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--no-saves", action="store_true")
    parser.add_argument("--no-mods", action="store_true")
    parser.add_argument("--no-components", action="store_true")
    parser.add_argument("--no-cache", action="store_true")
    parser.add_argument("--copy-cache", action="store_true")
    parser.add_argument("--report", type=Path)
    args = parser.parse_args(argv)
    try:
        source, target = check(args.source, args.target)
    except (Refused, OSError) as err:
        print(f"refused: {err}", file=sys.stderr)
        return 2
    print(f"reading {source}")
    plan = make_plan(source, target, saves=not args.no_saves, mods=not args.no_mods,
                     components=not args.no_components, cache=not args.no_cache, copy_cache=args.copy_cache)
    free = shutil.disk_usage(target).free
    plan.fit(free)
    totals = plan.totals()
    print(f"to copy: {totals['copy']['files']} files, {totals['copy']['bytes'] / 1048576:.0f} MB; "
          f"to link: {totals['link']['files']} files, {totals['link']['bytes'] / 1048576:.0f} MB (no space taken)")
    for line in plan.left_out:
        print(f"left out: {line}")
    if plan.shipped:
        print("kept as .shipped: " + ", ".join(path.name for path in plan.shipped))
    if args.dry_run:
        return 0
    if totals["copy"]["bytes"] + (256 << 20) > free:
        print(f"refused: {free / 1048576:.0f} MB are free on the drive of {target}", file=sys.stderr)
        return 2
    result = take_over(plan, source)
    problems = result["problems"]
    report = {"from": str(source), "to": str(target), "time": time.strftime("%Y-%m-%dT%H:%M:%S"), "totals": totals,
              "kept": len(plan.kept), "left_out": plan.left_out, "shipped": [str(p) for p in plan.shipped],
              "copied_instead_of_linked": result["copied_instead_of_linked"], "problems": problems}
    if args.report:
        args.report.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"done: {result['made']} files, {len(problems)} problems")
    for line in problems[:20]:
        print(f"  {line}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
