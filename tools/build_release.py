#!/usr/bin/env python3
"""Builds the portable release of the Cognac Launcher.

    python -I tools\\build_release.py [--out DIR] [--no-zip] [--bridge]
        [--desktop | --host CognacLauncher.exe | --webview2-nupkg FILE | --webview2-sdk DIR]

Run it with the Python that is to be bundled: a 64-bit CPython 3.12 or newer for Windows, installed from python.org
(its files are copied as they are; the PSF License allows that, and the licence goes along). The result, in
<out>\\Cognac-<version>-win64-portable\\Cognac (default <out>: dist beside this repository's tools):

    CognacLauncher.exe       Cognac Desktop with a bundled Electron window, no HTTP server or console
    CognacLauncher.bat       starts the same desktop app unless --no-window is explicitly requested
    python\\                  the bundled Python, isolated by its ._pth file (no PATH, registry or user site)
    launcher\\, tools\\, viewer\\, docs\\, mods\\, runtime\\README.txt, LICENSE, README.md, THIRD-PARTY-NOTICES.md
    SHA256SUMS.txt           every file of the package with its SHA-256

and beside it the zip and SHA256SUMS.txt for the zip. No runtime, no game file, nothing of this PC's settings goes
in. Install launcher/desktop dependencies before packaging. The legacy window can be taken ready made (--host) or built here with MSVC from the sources
and Microsoft's WebView2 SDK package given on the command line (launcher\\native\\host\\build.ps1 checks its hash).

--bridge also writes VictoriaEngine-<version>-win64-portable.zip: the same launcher in the layout that launcher 1.3.0
and its own updater expect (their release rule: that file name, the top folder VictoriaEngine, the program
VictoriaEngine.exe, launcher\\victora\\server.py and the VERSION line in launcher\\victora\\backend\\common.py). It is not
part of our releases: 1.3.0 takes it only from a release of a repository really named tsyeyeywy-jpg/VictoriaEngine, and
GitHub gives the addresses of the renamed one with CognacEngine (tests/test_cognac_bridge.py). The users of 1.3.0 move
by hand, as README.md says.
"""
from __future__ import annotations

import argparse
from pathlib import Path
import json
import hashlib
import os
import re
import shutil
import subprocess
import tempfile
import sys
import zipfile

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

APP_TREES = ("launcher/cognac", "launcher/native/fonts")
APP_FILES = ("docs/img/cognac-editor.png", "docs/img/cognac-overview.png",
             "tools/leonida_launcher.py", "tools/leonida_mods.py", "tools/leonida_saves.py", "tools/report_paths.py",
             "tools/analyze_frames.py", "tools/adopt_install.py", "tools/compare_ab.py", "tools/release_gate.py",
             "viewer/serve.py", "LICENSE", "README.md", "CognacLauncher.bat")
DOCS = ("cognac_1.6.md", "cognac_install.md", "cognac_runtimes.md", "cognac_troubleshooting.md", "cognac_launcher.md",
        "modding.md", "lua-modding.md", "WebView2-LICENSE.txt")
SKIP_NAMES = {"__pycache__", ".git", ".pytest_cache"}
SKIP_SUFFIXES = (".pyc", ".pyo", ".part", ".corrupt", ".tmp")

# The standard library without what the launcher never uses and what makes the package large: the test suites,
# IDLE, pip's installer, the turtle demos, and every package installed into this Python (site-packages).
LIB_SKIP = {"test", "tests", "idlelib", "ensurepip", "turtledemo", "site-packages", "__pycache__", "venv"}
DLL_SKIP = re.compile(r"^(_test|_ctypes_test|xxlimited|_xxtestfuzz|_xxinterpchannels|_xxsubinterpreters)", re.I)

RUNTIME_README = """A runtime may be put here.

If this folder already holds cognac-runtime.json, City is ready to configure. Otherwise use Versions to install it.
A runtime is what starts the game: the Cognac runtime of the same
release (the folder with bin\\Cognac.exe and cognac-runtime.json), or the package of another project (Leonida,
VIctory, a fork, or a runtime program with the .cmd it came with). Put its folder inside this one, and the launcher
finds it at its next start. Or add it from anywhere in Versions.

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

## Microsoft Edge WebView2 loader

`CognacLauncher.exe` contains the WebView2 loader library, statically linked from Microsoft's WebView2 SDK:
Copyright (C) Microsoft Corporation. All rights reserved. Redistribution and use in source and binary forms are
permitted under the conditions of the SDK's BSD-style licence (`docs\\WebView2-LICENSE.txt`). The WebView2 Runtime
itself is part of Windows and not of this package.

## Fonts

Manrope, Onest and Exo 2 variable font subsets are shipped locally in launcher/cognac/web/type.
See manrope-OFL.txt, onest-OFL.txt and exo-2-OFL.txt there for the SIL Open Font License.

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


def desktop_window(package, ver):
    src = Path(REPO) / "launcher/desktop"
    electron = src / "node_modules/electron/dist"
    if not (electron / "electron.exe").is_file():
        raise SystemExit("Run npm ci --prefix launcher/desktop and npm exec --prefix launcher/desktop -- electron --version first.")
    target = Path(package) / "launcher/desktop"
    shutil.copytree(electron, target, ignore=shutil.ignore_patterns("default_app.asar", "locales"))
    (target / "locales").mkdir()
    for locale in ("en-US", "ru"):
        shutil.copy2(electron / "locales" / (locale + ".pak"), target / "locales")
    (target / "electron.exe").rename(target / "CognacUI.exe")
    app = target / "resources/app"
    app.mkdir(parents=True)
    for name in ("main.cjs", "preload.cjs"):
        shutil.copy2(src / name, app / name)
    meta = json.loads((src / "package.json").read_text(encoding="utf8"))
    meta.pop("scripts", None)
    meta.pop("devDependencies", None)
    meta["version"] = ver
    (app / "package.json").write_text(json.dumps(meta), encoding="utf8")
    csc = Path(os.environ["WINDIR"]) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
    boot = Path(package) / "CognacLauncher.exe"
    icon = Path(package) / "launcher/cognac/web/img/desktop.ico"
    with tempfile.TemporaryDirectory() as folder:
        source = Path(folder) / "Launcher.cs"
        source.write_text((src / "Launcher.cs").read_text(encoding="utf8").replace("@VERSION@", ver), encoding="utf8")
        subprocess.run([str(csc), "/nologo", "/target:winexe", "/optimize+", "/platform:x64",
                    "/reference:System.Windows.Forms.dll", "/win32icon:" + str(icon),
                    "/out:" + str(boot), str(source)], check=True)
    say("Cognac Desktop: bundled Electron " + (target / "version").read_text().strip())


def native_window(out_exe: str, host: str | None, nupkg: str | None, sdk: str | None, ver: str) -> None:
    """CognacLauncher.exe into the package: the file given, or built from launcher\\native\\host."""
    if host is None:
        if not nupkg and not sdk:
            raise SystemExit("give the native window: --host CognacLauncher.exe, or --webview2-nupkg / --webview2-sdk to build it")
        script = os.path.join(REPO, "launcher", "native", "host", "build.ps1")
        build = os.path.join(REPO, "launcher", "native", "host", "build")
        # pwsh exports its own PSModulePath. Prefer the same shell for the SDK hash check.
        shell = shutil.which("pwsh.exe") or "powershell.exe"
        command = [shell, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, "-Out", build, "-Version", ver]
        command += ["-Nupkg", os.path.abspath(nupkg)] if nupkg else ["-WebView2Sdk", os.path.abspath(sdk)]
        done = subprocess.run(command, capture_output=True, text=True, errors="replace")
        host = os.path.join(build, "CognacLauncher.exe")
        if done.returncode != 0 or not os.path.isfile(host):
            raise SystemExit("the native window did not build:\n" + done.stdout + done.stderr)
    with open(host, "rb") as f:
        head = f.read(2)
        data = head + f.read()
    if head != b"MZ":
        raise SystemExit(f"{host} is not a Windows program")
    if ver.encode("utf-16-le") not in data:
        raise SystemExit(f"{host} is not version {ver}: build it again with -Version {ver}")
    shutil.copy2(host, out_exe)
    say(f"native window: {len(data)} bytes, SHA-256 {sha256(out_exe)}")


BRIDGE_SERVER = '''"""The entry of launcher 1.3.0 under its old path: the launcher is Cognac now (launcher/cognac)."""
import os
import runpy
import sys

target = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "cognac", "server.py")
sys.argv[0] = target
runpy.run_path(target, run_name="__main__")
'''
BRIDGE_COMMON = '''"""The version launcher 1.3.0's updater reads here. The launcher itself is launcher/cognac."""
VERSION = "{version}"
'''
# What launcher 1.3.0's updater copies out of an archive: everything else at the top is left out by it.
BRIDGE_TOP = ("python", "launcher", "docs", "viewer", "tools", "LICENSE", "README.md", "THIRD-PARTY-NOTICES.md")
BRIDGE_ARCHIVE_LIMIT = 96 << 20
BRIDGE_UNPACKED_LIMIT = 256 << 20


def bridge_files(package: str, ver: str) -> dict:
    """{name in the archive, below VictoriaEngine/: bytes or a path} of the bridge, from the finished package."""
    files: dict = {}
    for folder, _dirs, names in os.walk(package):
        for file_name in names:
            path = os.path.join(folder, file_name)
            rel = os.path.relpath(path, package).replace(os.sep, "/")
            if rel.split("/")[0] in BRIDGE_TOP:
                files[rel] = path
    files["VictoriaEngine.exe"] = os.path.join(package, "CognacLauncher.exe")
    files["VictoraLauncher.bat"] = os.path.join(package, "CognacLauncher.bat")
    files["launcher/victora/server.py"] = BRIDGE_SERVER.encode("utf-8")
    files["launcher/victora/backend/common.py"] = BRIDGE_COMMON.format(version=ver).encode("utf-8")
    return files


def write_bridge(package: str, out_dir: str, ver: str) -> str:
    """VictoriaEngine-<ver>-win64-portable.zip for launcher 1.3.0's own updater; returns its path."""
    if not re.fullmatch(r"\d+\.\d+\.\d+", ver):
        raise SystemExit(f"launcher 1.3.0 only takes a three-number version: {ver}")
    archive = os.path.join(out_dir, f"VictoriaEngine-{ver}-win64-portable.zip")
    if os.path.exists(archive):
        os.remove(archive)
    listed, total = [], 0
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name, source in sorted(bridge_files(package, ver).items()):
            if isinstance(source, bytes):
                data = source
            else:
                with open(source, "rb") as f:
                    data = f.read()
            z.writestr("VictoriaEngine/" + name, data)
            listed.append(f"{hashlib.sha256(data).hexdigest()}  {name}\n")
            total += len(data)
        z.writestr("VictoriaEngine/SHA256SUMS.txt", "".join(listed))
    if os.path.getsize(archive) > BRIDGE_ARCHIVE_LIMIT or total > BRIDGE_UNPACKED_LIMIT or len(listed) > 11999:
        raise SystemExit("the bridge is larger than launcher 1.3.0 accepts")
    return archive


def sha256(path: str) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def bundle_city(package: Path, archive: Path, city: Path, ver: str) -> Path:
    """Check an official runtime's contents before adding them to the separate full package."""
    match = re.fullmatch(r"Cognac-runtime-(\d+\.\d+\.\d+\.\d+)-win64\.zip", city.name)
    if not match:
        raise SystemExit("Expected Cognac-runtime-<version>-win64.zip")
    sys.path.insert(0, os.path.join(REPO, "launcher", "cognac", "backend"))
    import updates
    version = match.group(1)
    entries = updates.inspect_runtime_archive(city, version)
    destination = package / "runtime"
    updates._unpack(city, entries, destination)
    bundle = archive.with_name(f"Cognac-{ver}-with-runtime-{version}-win64.zip")
    shutil.copyfile(archive, bundle)
    with zipfile.ZipFile(bundle, "a", zipfile.ZIP_DEFLATED, compresslevel=6) as output:
        for name in sorted(entries):
            output.write(destination / name, "Cognac/runtime/" + name)
    return bundle


def main() -> int:
    ap = argparse.ArgumentParser(description="Build the portable Cognac Launcher release.")
    ap.add_argument("--out", default=os.path.join(REPO, "dist"))
    ap.add_argument("--no-zip", action="store_true")
    ap.add_argument("--city", type=Path, help="also bundle a verified Cognac-runtime-V-win64.zip with Desktop")
    ap.add_argument("--bridge", action="store_true", help="also the archive launcher 1.3.0 updates itself from; it takes it only from a release of a "
                         "repository named VictoriaEngine, so it is not part of CognacEngine's releases")
    ap.add_argument("--publish-desktop", action="store_true", help="sign and stage the Desktop update locally")
    ap.add_argument("--desktop", action="store_true", help="bundle the Electron window instead of WebView2")
    ap.add_argument("--host", help="a built CognacLauncher.exe of this version")
    ap.add_argument("--webview2-nupkg", help="Microsoft.Web.WebView2 package (.nupkg) to build the window with")
    ap.add_argument("--webview2-sdk", help="the same package unpacked")
    args = ap.parse_args()
    if not (args.host or args.webview2_nupkg or args.webview2_sdk):
        args.desktop = True
    if args.publish_desktop and (not args.desktop or args.no_zip):
        ap.error("--publish-desktop requires Desktop ZIP output")
    if args.city and args.no_zip:
        ap.error("--city builds a second ZIP and requires ZIP output")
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
        # The portable help viewer and older clients use the original guide names.
        source = os.path.splitext(doc)[0] + ".txt"
        shutil.copy2(os.path.join(REPO, "docs", source), os.path.join(package, "docs", doc))
        count += 1
    os.makedirs(os.path.join(package, "mods"), exist_ok=True)
    os.makedirs(os.path.join(package, "runtime"), exist_ok=True)
    with open(os.path.join(package, "runtime", "README.txt"), "w", encoding="utf-8", newline="\r\n") as f:
        f.write(RUNTIME_README)
    say(f"launcher: {count} files")

    python_version = bundle_python(os.path.join(package, "python"))
    with open(os.path.join(package, "THIRD-PARTY-NOTICES.md"), "w", encoding="utf-8", newline="\n") as f:
        notices = NOTICES.format(python_version=python_version)
        if args.desktop:
            notices = notices[:notices.index("## Microsoft Edge")] + (
                "## Electron and Chromium\n\nSee launcher/desktop/LICENSE and launcher/desktop/LICENSES.chromium.html.\n\n"
                + notices[notices.index("## Fonts"):])
        f.write(notices)
    if args.desktop:
        desktop_window(package, ver)
    else:
        native_window(os.path.join(package, "CognacLauncher.exe"), args.host, args.webview2_nupkg, args.webview2_sdk, ver)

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
        archives = [archive]
        if args.city:
            archives.append(bundle_city(Path(package), Path(archive), args.city, ver))
        if args.bridge:
            archives.append(write_bridge(package, os.path.abspath(args.out), ver))
        with open(os.path.join(os.path.abspath(args.out), "SHA256SUMS.txt"), "w", encoding="utf-8", newline="\n") as f:
            for path in archives:
                digest = sha256(path)
                f.write(f"{digest}  {os.path.basename(path)}\n")
                say(f"zip: {path} ({os.path.getsize(path) / 1048576:.1f} MB), SHA-256 {digest}")
        if args.publish_desktop:
            subprocess.run([sys.executable, "-I", "-B", str(Path(REPO) / "tools" / "publish_desktop.py"),
                            "--archive", archive], check=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
