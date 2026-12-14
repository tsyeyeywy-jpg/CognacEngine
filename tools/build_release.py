#!/usr/bin/env python3
"""Builds the portable release of the Cognac Launcher.

    python -I tools\\build_release.py [--out DIR] [--no-zip]

Run it with the Python that is to be bundled: a 64-bit CPython 3.12 or newer for Windows, installed from python.org
(its files are copied as they are; the PSF License allows that, and the licence goes along). The result, in
<out>\\Cognac-<version>-win64-portable\\Cognac (default <out>: dist beside this repository's tools):

    Cognac.exe       the starter (launcher\\starter\\Cognac.cs, built with the C# compiler of the
                             .NET Framework that is part of Windows)
    CognacLauncher.bat      the same from a console
    python\\                  the bundled Python, isolated by its ._pth file (no PATH, registry or user site)
    launcher\\, tools\\, viewer\\, docs\\, mods\\, runtime\\README.txt, LICENSE, README.md, THIRD-PARTY-NOTICES.md
    SHA256SUMS.txt           every file of the package with its SHA-256

and beside it the zip and SHA256SUMS.txt for the zip. No runtime, no game file, nothing of this PC's settings goes
in. Nothing is downloaded.
"""
from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
import zipfile

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

APP_TREES = ("launcher/cognac", "launcher/native/fonts")
APP_FILES = ("tools/leonida_launcher.py", "tools/leonida_mods.py", "tools/leonida_saves.py", "tools/report_paths.py",
             "viewer/serve.py", "LICENSE", "README.md", "CognacLauncher.bat")
DOCS = ("cognac_install.md", "cognac_runtimes.md", "cognac_troubleshooting.md", "cognac_launcher.md",
        "modding.md", "lua-modding.md")
SKIP_NAMES = {"__pycache__", ".git", ".pytest_cache"}
SKIP_SUFFIXES = (".pyc", ".pyo", ".part", ".corrupt", ".tmp")

# The standard library without what the launcher never uses and what makes the package large: the test suites,
# IDLE, pip's installer, the turtle demos, and every package installed into this Python (site-packages).
LIB_SKIP = {"test", "tests", "idlelib", "ensurepip", "turtledemo", "site-packages", "__pycache__", "venv"}
DLL_SKIP = re.compile(r"^(_test|_ctypes_test|xxlimited|_xxtestfuzz|_xxinterpchannels|_xxsubinterpreters)", re.I)

RUNTIME_README = """A runtime may be put here.

The launcher contains no runtime. A runtime is what starts the game: a Leonida package (the folder with
scripts\\play-d3d12.ps1 and d3d12\\target\\play\\leonida.exe), a VIctory checkout, or a runtime executable with the
.cmd it came with. Put its folder inside this one (for example runtime\\Leonida\\...), and the launcher finds it at
its next start. Or add it from anywhere in Settings -> Runtime.

Each runtime comes from its own project, under its own licence. See docs\\cognac_runtimes.md.
"""

NOTICES = """# Third-party notices

The Cognac Launcher is licensed GPL-3.0-or-later (`LICENSE`). The portable package also contains:

## Python {python_version}

`python\\`: CPython for Windows (64-bit), copied from the python.org distribution, without its test suites, IDLE,
pip's installer and the turtle demos. Licensed under the Python Software Foundation License Version 2; the full text,
with the licences of the libraries Python bundles (among them OpenSSL, libffi, SQLite, zlib, Tcl/Tk, expat, bzip2,
xz, mpdecimal), is in `python\\LICENSE.txt`.

## Microsoft Visual C++ runtime

`python\\vcruntime140.dll`, `python\\vcruntime140_1.dll`: part of the Python distribution above, redistributed with
it under the Microsoft Visual C++ Redistributable terms.

## Fonts

`launcher\\native\\fonts`: under the SIL Open Font License 1.1; each font's licence file is next to it.

## Not included

No runtime (Leonida, VIctory or a fork), no NVIDIA or AMD SDK file, and nothing of any game is part of this package.
"""


def say(*parts) -> None:
    print(*parts, flush=True)


def version() -> str:
    with open(os.path.join(REPO, "launcher", "cognac", "backend", "common.py"), encoding="utf-8") as f:
        found = re.search(r'^VERSION = "([^"]+)"', f.read(), re.M)
    if not found:
        raise SystemExit("VERSION not found in launcher/cognac/backend/common.py")
    return found.group(1)


def copy_tree(src: str, dst: str, skip_dirs=SKIP_NAMES, keep=lambda rel: True) -> int:
    count = 0
    for folder, dirs, files in os.walk(src):
        dirs[:] = sorted(d for d in dirs if d not in skip_dirs)
        for name in sorted(files):
            if name.endswith(SKIP_SUFFIXES):
                continue
            path = os.path.join(folder, name)
            rel = os.path.relpath(path, src)
            if not keep(rel):
                continue
            target = os.path.join(dst, rel)
            os.makedirs(os.path.dirname(target), exist_ok=True)
            shutil.copy2(path, target)
            count += 1
    return count


def bundle_python(dst: str) -> str:
    """The running Python's files into dst (python\\), with a ._pth that isolates it. Returns its version."""
    if os.name != "nt" or sys.maxsize <= 2 ** 32:
        raise SystemExit("run this with a 64-bit Python for Windows: it is the one that gets bundled")
    if sys.version_info < (3, 12):
        raise SystemExit("the launcher needs Python 3.12 or newer")
    home = sys.base_prefix
    tag = f"python{sys.version_info.major}{sys.version_info.minor}"
    os.makedirs(dst, exist_ok=True)
    for name in ("python.exe", "pythonw.exe", "python3.dll", tag + ".dll", "vcruntime140.dll", "vcruntime140_1.dll",
                 "LICENSE.txt"):
        src = os.path.join(home, name)
        if not os.path.isfile(src):
            if name == "vcruntime140_1.dll":
                continue
            raise SystemExit(f"{name} is not in {home}: is this a python.org install?")
        shutil.copy2(src, os.path.join(dst, name))
    dlls = copy_tree(os.path.join(home, "DLLs"), os.path.join(dst, "DLLs"),
                     keep=lambda rel: not DLL_SKIP.match(os.path.basename(rel)))
    lib = copy_tree(os.path.join(home, "Lib"), os.path.join(dst, "Lib"), skip_dirs=SKIP_NAMES | LIB_SKIP)
    tcl = 0
    if os.path.isdir(os.path.join(home, "tcl")):
        # Tk for the folder dialog when Windows PowerShell cannot show it (the launcher's fallback)
        tcl = copy_tree(os.path.join(home, "tcl"), os.path.join(dst, "tcl"),
                        keep=lambda rel: not rel.lower().startswith(("tix", "tcl8\\8.6\\tm", "demos")) and
                        "\\demos\\" not in rel.lower())
    # A ._pth file: sys.path is exactly these folders; PYTHONPATH, PYTHONHOME, the registry and the user's site
    # folder are ignored, so a Python installed on the PC never mixes in.
    with open(os.path.join(dst, tag + "._pth"), "w", encoding="utf-8", newline="\r\n") as f:
        f.write("Lib\nDLLs\n")
    say(f"python {sys.version.split()[0]}: {dlls} DLLs/pyd, {lib} Lib files, {tcl} tcl files")
    return sys.version.split()[0]


def csc() -> str | None:
    root = os.environ.get("SystemRoot", r"C:\Windows")
    for framework in ("Framework64", "Framework"):
        path = os.path.join(root, "Microsoft.NET", framework, "v4.0.30319", "csc.exe")
        if os.path.isfile(path):
            return path
    return None


def build_starter(out_exe: str) -> None:
    compiler = csc()
    if compiler is None:
        raise SystemExit("the C# compiler of the .NET Framework 4 (csc.exe) is not on this PC")
    source = os.path.join(REPO, "launcher", "starter", "Cognac.cs")
    icon = os.path.join(REPO, "launcher", "cognac", "web", "img", "cognac.ico")
    command = [compiler, "/nologo", "/target:winexe", "/optimize+", "/win32icon:" + icon, "/out:" + out_exe, source]
    done = subprocess.run(command, capture_output=True, text=True, errors="replace")
    if done.returncode != 0 or not os.path.isfile(out_exe):
        raise SystemExit("the starter did not build:\n" + done.stdout + done.stderr)
    say(f"starter: {os.path.getsize(out_exe)} bytes")


def sha256(path: str) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def main() -> int:
    ap = argparse.ArgumentParser(description="Build the portable Cognac Launcher release.")
    ap.add_argument("--out", default=os.path.join(REPO, "dist"))
    ap.add_argument("--no-zip", action="store_true")
    args = ap.parse_args()
    ver = version()
    name = f"Cognac-{ver}-win64-portable"
    stage = os.path.join(os.path.abspath(args.out), name)
    package = os.path.join(stage, "Cognac")
    if os.path.exists(stage):
        shutil.rmtree(stage)
    os.makedirs(package)

    count = 0
    for tree in APP_TREES:
        count += copy_tree(os.path.join(REPO, tree), os.path.join(package, tree))
    for rel in APP_FILES:
        target = os.path.join(package, rel)
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy2(os.path.join(REPO, rel), target)
        count += 1
    os.makedirs(os.path.join(package, "docs"), exist_ok=True)
    for doc in DOCS:
        shutil.copy2(os.path.join(REPO, "docs", doc), os.path.join(package, "docs", doc))
        count += 1
    os.makedirs(os.path.join(package, "mods"), exist_ok=True)
    os.makedirs(os.path.join(package, "runtime"), exist_ok=True)
    with open(os.path.join(package, "runtime", "README.txt"), "w", encoding="utf-8", newline="\r\n") as f:
        f.write(RUNTIME_README)
    say(f"launcher: {count} files")

    python_version = bundle_python(os.path.join(package, "python"))
    with open(os.path.join(package, "THIRD-PARTY-NOTICES.md"), "w", encoding="utf-8", newline="\n") as f:
        f.write(NOTICES.format(python_version=python_version))
    build_starter(os.path.join(package, "Cognac.exe"))

    files = []
    for folder, _dirs, names in os.walk(package):
        for file_name in names:
            files.append(os.path.join(folder, file_name))
    files.sort(key=lambda p: os.path.relpath(p, package).lower())
    with open(os.path.join(package, "SHA256SUMS.txt"), "w", encoding="utf-8", newline="\n") as f:
        for path in files:
            f.write(f"{sha256(path)}  {os.path.relpath(path, package).replace(os.sep, '/')}\n")
    total = sum(os.path.getsize(p) for p in files)
    say(f"package: {len(files)} files, {total / 1048576:.1f} MB")

    if not args.no_zip:
        archive = os.path.join(os.path.abspath(args.out), name + ".zip")
        if os.path.exists(archive):
            os.remove(archive)
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for folder, _dirs, names in os.walk(package):
                for file_name in sorted(names):
                    path = os.path.join(folder, file_name)
                    z.write(path, os.path.relpath(path, stage))
        digest = sha256(archive)
        with open(os.path.join(os.path.abspath(args.out), "SHA256SUMS.txt"), "w", encoding="utf-8", newline="\n") as f:
            f.write(f"{digest}  {os.path.basename(archive)}\n")
        say(f"zip: {archive} ({os.path.getsize(archive) / 1048576:.1f} MB), SHA-256 {digest}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
