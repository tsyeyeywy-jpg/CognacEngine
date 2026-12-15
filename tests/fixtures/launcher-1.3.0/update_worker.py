"""Standalone portable updater. Run from a private temporary Python after the launcher exits."""
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
import zipfile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def safe(name):
    for part in name.split("/"):
        if part in ("", ".", "..") or part.endswith((" ", ".")) or re.search(r'[<>:"\\|?*\x00-\x1f]', part):
            return False
        if re.fullmatch(r"(?i)(con|aux|prn|nul|com[1-9]|lpt[1-9])", part.split(".")[0]):
            return False
    return True


def unpack(file, stage, sha, version):
    if digest(file) != sha:
        raise ValueError("Wrong release hash")
    with zipfile.ZipFile(file) as z:
        if sum(i.file_size for i in z.infolist()) > 256 << 20 or len(z.infolist()) > 12000:
            raise ValueError("Release is too large")
        sums = z.read("VictoriaEngine/SHA256SUMS.txt").decode("utf8")
        hashes = {}
        for line in sums.splitlines():
            h, path = line.split("  ", 1)
            if not safe(path) or not re.fullmatch("[a-f0-9]{64}", h):
                raise ValueError("Invalid checksum manifest")
            hashes[path] = h
        files = []
        seen = set()
        for info in z.infolist():
            if info.is_dir():
                continue
            prefix, _, name = info.filename.partition("/")
            if prefix != "VictoriaEngine" or not safe(name) or name.casefold() in seen:
                raise ValueError("Unexpected release path")
            seen.add(name.casefold())
            if name.split("/")[0] not in ("python","launcher","docs","viewer","tools","VictoriaEngine.exe",
                    "SHA256SUMS.txt","LICENSE","README.md","THIRD-PARTY-NOTICES.md","VictoraLauncher.bat"):
                continue  # runtime, caches, logs, mods and user files are never installed by an update
            dest = stage/name
            dest.parent.mkdir(parents=True, exist_ok=True)
            with z.open(info) as src, dest.open("xb") as out:
                shutil.copyfileobj(src, out)
            if name != "SHA256SUMS.txt" and digest(dest) != hashes.get(name):
                raise ValueError("Unexpected file contents: " + name)
            files.append(name)
        for key in ("VictoriaEngine.exe","python/python.exe","launcher/victora/server.py","launcher/victora/backend/common.py"):
            if key not in files:
                raise ValueError("Incomplete release")
        code = (stage/"launcher/victora/backend/common.py").read_text(encoding="utf8")
        if 'VERSION = "'+version+'"' not in code.splitlines():
            raise ValueError("Wrong launcher version")
        return files


def apply(root, stage, files, backup):
    done = []
    try:
        for name in sorted(files,key=lambda x: x != "VictoriaEngine.exe"):
            dst = root / name
            if dst.resolve() != dst or not dst.resolve().is_relative_to(root):
                raise ValueError("Unexpected link in installation")
            dst.parent.mkdir(parents=True,exist_ok=True)
            old = None
            if dst.exists():
                if digest(dst) == digest(stage/name):
                    continue
                old = backup/name
                old.parent.mkdir(parents=True,exist_ok=True)
                shutil.copy2(dst,old)
            for attempt in range(80):
                try:
                    os.replace(stage/name,dst)
                    break
                except PermissionError:
                    if attempt == 79:
                        raise
                    time.sleep(.25)
            done.append((dst,old))
    except Exception:
        for dst, old in reversed(done):
            if old:
                os.replace(old,dst)
            else:
                dst.unlink(missing_ok=True)
        raise


def main(root, pid, sha, version):
    import ctypes
    kernel = ctypes.WinDLL("kernel32",use_last_error=True)
    kernel.OpenProcess.restype = ctypes.c_void_p
    handle = kernel.OpenProcess(0x00100000,False,int(pid))
    if handle:
        try:
            if kernel.WaitForSingleObject(ctypes.c_void_p(handle),90000) != 0:
                raise TimeoutError("Server did not exit")
        finally:
            kernel.CloseHandle(ctypes.c_void_p(handle))
    root = Path(root).resolve(strict=True)
    if not (root/"VictoriaEngine.exe").is_file() or (root/".git").exists():
        raise ValueError("Expected a portable launcher")
    with tempfile.TemporaryDirectory(dir=root,prefix=".ve-upgrade-") as tmp:
        stage = Path(tmp)
        files = unpack(Path(__file__).with_name("release.zip"),stage,sha,version)
        backup = Path(tempfile.mkdtemp(dir=root,prefix="previous-launcher-"))
        apply(root,stage,files,backup)
    subprocess.Popen([str(root/"VictoriaEngine.exe")],cwd=root)


if __name__ == "__main__":
    try:
        main(*sys.argv[1:])
    except Exception:
        import ctypes
        Path(__file__).with_name("error.log").write_text(traceback.format_exc(),encoding="utf8")
        ctypes.windll.user32.MessageBoxW(None,"Update failed. See "+str(Path(__file__).with_name("error.log")),"VictoriaEngine",16)
