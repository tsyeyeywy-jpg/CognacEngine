#!/usr/bin/env python3
"""Packs the built mod for a release, into dist/:

  jf-pc-native-controls-<version>.zip          what a player installs
  jf-pc-native-controls-<version>-symbols.zip  the PDB, to read crash reports with
  SHA256SUMS.txt
  release-notes.md                             the version's section of CHANGELOG.md

usage: package.py [--target-dir target/release] [--tag v1.2.3]
With --tag, the tag must be the version in apps/native-mod/Cargo.toml.
"""

import argparse
import hashlib
import json
import re
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NAME = "jf-pc-native-controls"
TARGET = "x86_64-pc-windows-msvc"
LICENSE_FILE = re.compile(r"(licen[sc]e|copying|copyright|notice|unlicense)", re.I)
# Sources in the tree that are not crates of their own.
BUNDLED = {
    "opus": ROOT / "third-party/opus-1.5.2",
    "libdeflate": ROOT / "third-party/libdeflate-1.27",
    "D3D12MemoryAllocator": ROOT / "crates/larp-gpu/d3d12ma",
}


def notes(version):
    """The version's section of the changelog, without its heading."""
    text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    found = re.search(rf"^## {re.escape(version)}[ \t]*\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    if not found or not found[1].strip():
        sys.exit(f"CHANGELOG.md has no text under '## {version}'")
    return found[1].strip() + "\n"


def license_files(folder):
    return sorted(p for p in folder.iterdir() if p.is_file() and LICENSE_FILE.match(p.name))


def licenses():
    """(name in the zip, file) of every licence text of what is linked into the DLL."""
    out = []
    for name, folder in BUNDLED.items():
        files = license_files(folder)
        if not files:
            sys.exit(f"no licence text in {folder}")
        out += [(f"{name}/{f.name}", f) for f in files]
    meta = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET], cwd=ROOT
        )
    )
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo = [p["id"] for p in meta["packages"] if p["name"] == "native-mod"]
    linked = set()
    while todo:
        one = todo.pop()
        if one not in linked:
            linked.add(one)
            todo += [d["pkg"] for d in nodes[one]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    bare = []
    for package in sorted((p for p in meta["packages"] if p["id"] in linked and p["source"]), key=lambda p: p["name"]):
        files = license_files(Path(package["manifest_path"]).parent)
        label = f"{package['name']}-{package['version']}"
        out += [(f"{label}/{f.name}", f) for f in files]
        if not files:
            bare.append(f"{label}: {package['license']}, {package['repository']}")
    return out, bare


def main():
    args = argparse.ArgumentParser()
    args.add_argument("--target-dir", type=Path, default=ROOT / "target/release")
    args.add_argument("--tag")
    args = args.parse_args()

    manifest = (ROOT / "apps/native-mod/Cargo.toml").read_text(encoding="utf-8")
    version = re.search(r'^version = "(.+)"', manifest, re.M)[1]
    if args.tag and args.tag != f"v{version}":
        sys.exit(f"the tag is {args.tag}, but apps/native-mod/Cargo.toml says {version}")
    text = notes(version)

    dist = ROOT / "dist"
    shutil.rmtree(dist, ignore_errors=True)
    dist.mkdir()
    texts, bare = licenses()
    player, symbols = dist / f"{NAME}-{version}.zip", dist / f"{NAME}-{version}-symbols.zip"
    # Some crates' licence files are dated 1970, which a zip has no room for: they get its first date.
    with zipfile.ZipFile(player, "w", zipfile.ZIP_DEFLATED, compresslevel=9, strict_timestamps=False) as z:
        z.write(args.target_dir / "native_input.dll", "mods/native_input.dll")
        for name in ["README.md", "CHANGELOG.md", "LICENSE", "docs/native-input-defaults.md", "docs/native-bindings.example.ini", "docs/native-input.example.ini"]:
            z.write(ROOT / name, name)
        for name, file in texts:
            z.write(file, f"third-party-licenses/{name}")
        if bare:
            z.writestr("third-party-licenses/without-a-text.txt", "\n".join(bare) + "\n")
    with zipfile.ZipFile(symbols, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        z.write(args.target_dir / "native_input.pdb", "native_input.pdb")
    (dist / "SHA256SUMS.txt").write_bytes(
        "".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in (player, symbols)).encode()
    )
    (dist / "release-notes.md").write_bytes(text.encode())
    for p in sorted(dist.iterdir()):
        print(f"{p.stat().st_size:>10}  {p.name}")


main()
