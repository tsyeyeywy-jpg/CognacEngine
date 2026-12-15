#!/usr/bin/env python3
"""Sets up a new Cognac runtime folder from an existing one, so the new build starts warm and the old one stays as it is.

    python -I tools/adopt_install.py --from D:\\CognacEngine-3060 --to D:\\CognacEngine-3060-Optimized\\runtime [--dry-run]
        [--no-saves] [--no-mods] [--no-components] [--no-cache] [--copy-cache] [--report FILE]

--to is a folder that already holds the new runtime package (bin\\Cognac.exe, cognac-runtime.json). Into it go, from
the existing installation:

    user files      user.env, user.ps1, controls.ini, options.ini, game-dir.txt, cognac-settings.json: copied
    data\\           saves and the game's settings: copied (the two installations then go their own ways)
    mods\\, profiles\\                          copied
    bin\\<component>  DLSS, D3D12 Agility, FSR, XeSS, Streamline, ... as installed there: copied
    cache\\          the translated shaders, the compiled pipelines' blobs and the converted images never change once
                    written (each is written under a temporary name and renamed): hard links, no space taken. The
                    lists the runtime appends to are copied. The decoded storage cache (cache\\dstorage) is made for one
                    build of the program and written in place: left out, the runtime makes it again.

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


class Refused(Exception):
    """The two folders cannot be used (the text is for the user)."""


def sha256(path: Path) -> str:
    with open(path, "rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check(source: Path, target: Path) -> tuple[Path, Path]:
    source, target = source.resolve(), target.resolve()
    if not (source / "bin").is_dir() or not ((source / "cognac-runtime.json").is_file() or (source / "cache").is_dir()):
        raise Refused(f"{source} is not a Cognac installation (no bin, cognac-runtime.json or cache)")
    if not (target / "bin" / "Cognac.exe").is_file() or not (target / "cognac-runtime.json").is_file():
        raise Refused(f"{target} holds no Cognac runtime yet (bin\\Cognac.exe, cognac-runtime.json)")
    if source == target or source in target.parents or target in source.parents:
        raise Refused("the two installations must be separate folders")
    lock = source / "logs" / "runtime.lock"
    if lock.is_file():
        try:        # the running game holds this file (launch.ps1): its lists may be half written now
            with open(lock, "r+b"):
                pass
        except PermissionError as err:
            raise Refused("the game of the existing installation is running: end it first") from err
        except OSError:
            pass
    return source, target


def links_possible(source: Path, target: Path) -> bool:
    return os.stat(source).st_dev == os.stat(target).st_dev


class Plan:
    """What would be done: (kind, source, target) with kind copy or link; made first, carried out after."""

    def __init__(self) -> None:
        self.steps: list[tuple[str, Path, Path]] = []
        self.kept: list[str] = []
        self.left_out: list[str] = []
        self.shipped: list[Path] = []

    def file(self, kind: str, source: Path, target: Path) -> None:
        if target.exists():
            self.kept.append(str(target))
        else:
            self.steps.append((kind, source, target))

    def tree(self, kind: str, source: Path, target: Path) -> None:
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
                        self.file(kind, path, target / path.relative_to(source))

    def totals(self) -> dict:
        result = {"copy": [0, 0], "link": [0, 0]}
        for kind, source, _target in self.steps:
            result[kind][0] += 1
            result[kind][1] += source.stat().st_size
        return {kind: {"files": count, "bytes": size} for kind, (count, size) in result.items()}


def make_plan(source: Path, target: Path, saves=True, mods=True, components=True, cache=True, copy_cache=False) -> Plan:
    plan = Plan()
    for name in USER_FILES:
        if (source / name).is_file():
            plan.file("copy", source / name, target / name)
    for name in DEFAULTED_FILES:
        if not (source / name).is_file():
            continue
        if (target / name).is_file() and sha256(source / name) != sha256(target / name):
            plan.shipped.append(target / name)
            plan.steps.append(("copy", source / name, target / name))
        else:
            plan.file("copy", source / name, target / name)
    if saves:
        plan.tree("copy", source / "data", target / "data")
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
        if (source / "cache" / "dstorage").is_dir():
            plan.left_out.append("cache\\dstorage (decoded for one build of the program, written in place)")
    return plan


def carry_out(plan: Plan, workers: int = 8, say=print) -> dict:
    """Does the steps. Returns {failed: [...], made: n}. A link that cannot be made is copied instead."""
    for path in plan.shipped:
        os.replace(path, path.with_name(path.name + ".shipped"))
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
            shutil.copy2(source, target)
            if os.path.getsize(source) != os.path.getsize(target):
                raise OSError("the copy has another size")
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
            if time.monotonic() - shown > 5:
                shown = time.monotonic()
                say(f"  {done} of {len(plan.steps)}")
    return {"made": done - len(failed), "failed": failed, "copied_instead_of_linked": copied_instead}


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
    totals = plan.totals()
    print(f"to copy: {totals['copy']['files']} files, {totals['copy']['bytes'] / 1048576:.0f} MB; "
          f"to link: {totals['link']['files']} files, {totals['link']['bytes'] / 1048576:.0f} MB (no space taken)")
    for line in plan.left_out:
        print(f"left out: {line}")
    if plan.shipped:
        print("kept as .shipped: " + ", ".join(path.name for path in plan.shipped))
    if args.dry_run:
        return 0
    free = shutil.disk_usage(target).free
    if totals["copy"]["bytes"] + (256 << 20) > free:
        print(f"refused: {free / 1048576:.0f} MB are free on the drive of {target}", file=sys.stderr)
        return 2
    result = carry_out(plan)
    problems = result["failed"] + verify(plan)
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
