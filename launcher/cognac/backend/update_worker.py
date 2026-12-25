"""Standalone portable updater of the Cognac Launcher. Standard library only.

The launcher (backend/updates.py) downloads the release archive, checks it with inspect_release(), copies the bundled
Python and this file into a private temporary folder and runs:

    python -I update_worker.py <launcher root> <launcher pid> <archive sha256> <version> [--health]

Then this process:
  1. waits for the launcher to exit, and for a running game (a runtime's bin\\Cognac.exe, leonida.exe) to end;
  2. checks the archive again (SHA-256, every file against SHA256SUMS.txt, paths, the VERSION line) and unpacks the
     launcher's own folders only (never runtime\\, mods\\, caches, logs or user files);
  3. moves every file it replaces into backup\\launcher-<old version>-<time>\\ and puts the new ones in place; files
     the previous package brought, the new one no longer has and nobody changed go to the backup as well;
  4. starts the new launcher and, with --health, waits up to two minutes for it to write the health file named in
     COGNAC_UPDATE_HEALTH (server.py does so once it serves its page);
  5. when the new launcher does not start, ends it, puts every file back and starts the previous launcher.

The outcome is written to <root>\\.ve-update-result.json for the launcher to show. Launcher 1.3.0's own updater is
the older version of this file: it only takes an archive of the old names, which tools/build_release.py --bridge
makes of the same launcher.

The launcher's program is CognacLauncher.exe (the native window). A folder that came from the bridge starts with the
program under its old name, VictoriaEngine.exe; Cognac.exe was the starter of packages before the native window.
"""
import ctypes
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
import zipfile

PROGRAM = "CognacLauncher.exe"
FORMER_PROGRAMS = ("Cognac.exe", "VictoriaEngine.exe")      # what started the launcher in earlier packages
TOP = ("python", "launcher", "docs", "viewer", "tools", PROGRAM, "SHA256SUMS.txt", "LICENSE",
       "README.md", "THIRD-PARTY-NOTICES.md", "CognacLauncher.bat")
# What a package of before may have had at its top: moved to the backup when the new one has it no more.
FORMER_TOP = TOP + FORMER_PROGRAMS + ("VictoraLauncher.bat",)
REQUIRED = (PROGRAM, "python/python.exe", "launcher/cognac/server.py", "launcher/cognac/pipe.py",
            "launcher/cognac/backend/common.py", "launcher/cognac/backend/update_worker.py")
HEALTH_SECONDS = 120
GAME_WAIT_SECONDS = 600
BACKUPS_KEPT = 2
ARCHIVE_LIMIT = 240 << 20
UNPACKED_LIMIT = 640 << 20


def digest(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def program(root):
    """What starts the launcher in this folder: CognacLauncher.exe, or the program of an earlier package; None when
    there is none (not a portable launcher)."""
    for name in (PROGRAM, *FORMER_PROGRAMS):
        if (Path(root) / name).is_file():
            return Path(root) / name
    return None


def safe(name):
    if not name or name.startswith("/") or "\\" in name or ":" in name:
        return False
    for part in name.split("/"):
        if part in ("", ".", "..") or part.endswith((" ", ".")) or re.search(r'[<>:"\\|?*\x00-\x1f]', part):
            return False
        if re.fullmatch(r"(?i)(con|aux|prn|nul|com[1-9]|lpt[1-9])", part.split(".")[0]):
            return False
    return True


def version_of(common_py):
    try:
        text = Path(common_py).read_text(encoding="utf8")
    except OSError:
        return None
    found = re.search(r'^VERSION = "([^"]+)"$', text, re.M)
    return found.group(1) if found else None


def inspect_release(file, sha, version):
    """[(ZipInfo, name, sha256)] of the files an update installs; ValueError when the archive is not the release."""
    file = Path(file)
    if file.stat().st_size > ARCHIVE_LIMIT:
        raise ValueError("Release is too large")
    if digest(file) != sha:
        raise ValueError("Wrong release hash")
    with zipfile.ZipFile(file) as z:
        infos = z.infolist()
        if sum(i.file_size for i in infos) > UNPACKED_LIMIT or len(infos) > 12000:
            raise ValueError("Release is too large")
        sums = z.read("Cognac/SHA256SUMS.txt").decode("utf8")
        hashes = {}
        for line in sums.splitlines():
            if not line.strip():
                continue
            h, path = line.split("  ", 1)
            if not safe(path) or not re.fullmatch("[a-f0-9]{64}", h):
                raise ValueError("Invalid checksum manifest")
            hashes[path] = h
        chosen, seen = [], set()
        for info in infos:
            if info.is_dir():
                continue
            prefix, _, name = info.filename.partition("/")
            if prefix != "Cognac" or not safe(name) or name.casefold() in seen:
                raise ValueError("Unexpected release path")
            seen.add(name.casefold())
            if name.split("/")[0] not in TOP:
                continue  # runtime, caches, logs, mods and user files are never installed by an update
            if name != "SHA256SUMS.txt" and name not in hashes:
                raise ValueError("A file is not in the checksum list: " + name)
            chosen.append((info, name, hashes.get(name)))
        names = {name for _, name, _ in chosen}
        for key in REQUIRED:
            if key not in names:
                raise ValueError("Incomplete release: no " + key)
        common = z.read("Cognac/launcher/cognac/backend/common.py").decode("utf8")
        if 'VERSION = "' + version + '"' not in common.splitlines():
            raise ValueError("Wrong launcher version")
        return chosen


def unpack(file, stage, sha, version):
    chosen = inspect_release(file, sha, version)
    files = []
    with zipfile.ZipFile(file) as z:
        for info, name, expected in chosen:
            dest = Path(stage) / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            with z.open(info) as src, dest.open("xb") as out:
                shutil.copyfileobj(src, out)
            if name != "SHA256SUMS.txt" and digest(dest) != expected:
                raise ValueError("Unexpected file contents: " + name)
            files.append(name)
    return files


JOURNAL = ".cognac-update.jsonl"


def record(path, entry, mode="a"):
    with path.open(mode, encoding="utf8", newline="\n") as file:
        file.write(json.dumps(entry)+"\n")
        file.flush()
        os.fsync(file.fileno())


def recover(root):
    """Offline recovery. Validate every affected path and both hashes before touching any files."""
    root = Path(root).resolve(strict=True)
    journal = root / JOURNAL
    if journal.resolve() != journal or journal.stat().st_size > 16 << 20:
        raise ValueError("Unexpected journal path or size")
    if game_running() or any(Path(p) == program(root) for p in process_paths()):
        raise RuntimeError("Close the launcher and game before recovery")
    lines = journal.read_bytes().split(b"\n")[:-1]  # torn tail never reached os.replace
    info = json.loads(lines[0])
    name = info["backup"]
    if not re.fullmatch(r"launcher-(?:[0-9.]+|unknown)-\d{8}-\d{6}", name):
        raise ValueError("Unexpected backup")
    if not wait_pid(info["pid"], 0):
        raise RuntimeError("Update still running")
    backup = root / "backup" / name
    if backup.resolve() != backup or not backup.is_dir():
        raise ValueError("Missing backup")
    done = []
    for line in lines[1:]:
        rel, before, after = json.loads(line)
        if not safe(rel) or rel.split("/")[0] not in FORMER_TOP:
            raise ValueError("Unexpected recovery path")
        dst, old = root / rel, backup / rel
        if dst.resolve() != dst or old.resolve() != old:
            raise ValueError("Unexpected link")
        now = digest(dst) if dst.exists() else None
        if now == before:
            continue
        if now != after or (before is not None and digest(old) != before):
            raise ValueError("Files changed since the update: " + rel)
        done.append((dst, old if before is not None else None))
    restore(done)
    journal.unlink()
    return len(done)


def apply(root, stage, files, backup, journal=None):
    """Moves the staged files into root; returns [(path, kept copy or None)] for restore(). Restores and raises on
    any failure."""
    done = []
    try:
        for name in sorted(files, key=lambda x: x != PROGRAM):
            dst = root / name
            if dst.resolve() != dst or not dst.resolve().is_relative_to(root):
                raise ValueError("Unexpected link in installation")
            dst.parent.mkdir(parents=True, exist_ok=True)
            old = None
            if dst.exists():
                if digest(dst) == digest(stage / name):
                    continue
                old = backup / name
                old.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(dst, old)
            if journal:
                record(journal, [name, digest(old) if old else None, digest(stage / name)])
            for attempt in range(80):
                try:
                    os.replace(stage / name, dst)
                    break
                except PermissionError:
                    if attempt == 79:
                        raise
                    time.sleep(.25)
            done.append((dst, old))
    except Exception:
        restore(done)
        if journal: journal.unlink(missing_ok=True)
        raise
    return done


def listed_files(root):
    """{name: sha256} of the package installed in root, from its own SHA256SUMS.txt; {} when it cannot be read."""
    try:
        text = (Path(root) / "SHA256SUMS.txt").read_text(encoding="utf8")
    except (OSError, ValueError):
        return {}
    listed = {}
    for line in text.splitlines():
        h, separator, name = line.partition("  ")
        if separator and re.fullmatch("[a-f0-9]{64}", h) and safe(name) and name.split("/")[0] in FORMER_TOP:
            listed[name] = h
    return listed


def retire(root, former, files, backup, done, journal=None):
    """Moves files of the former package that the new one does not have into the backup: only those its checksum list
    names and that still have the listed contents, so nothing a user added or changed goes. Appends to `done`."""
    for name, h in sorted(former.items()):
        path = root / name
        if name in files or not path.is_file() or path.resolve() != path or digest(path) != h:
            continue
        old = backup / name
        old.parent.mkdir(parents=True, exist_ok=True)
        try:
            shutil.copy2(path, old)
            if journal:
                record(journal, [name, h, None])
            path.unlink()
        except OSError:
            continue        # still open somewhere: an old file left behind does no harm
        done.append((path, old))
        for folder in path.parents:
            if folder == root:
                break
            try:
                folder.rmdir()      # only when nothing is left in it
            except OSError:
                break


def restore(done):
    for dst, old in reversed(done):
        for attempt in range(40):
            try:
                if old:
                    dst.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(old, dst)
                else:
                    dst.unlink(missing_ok=True)
                break
            except PermissionError:
                if attempt == 39: raise
                time.sleep(.25)


# ---------------------------------------------------------------- processes (Windows)

def process_paths():
    """The image paths of the running processes this user can see (EnumProcesses, QueryFullProcessImageNameW)."""
    if os.name != "nt":
        return []
    psapi = ctypes.WinDLL("psapi")
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.restype = ctypes.c_void_p
    ids = (ctypes.c_ulong * 8192)()
    needed = ctypes.c_ulong()
    if not psapi.EnumProcesses(ids, ctypes.sizeof(ids), ctypes.byref(needed)):
        return []
    paths = []
    for pid in ids[:needed.value // ctypes.sizeof(ctypes.c_ulong)]:
        handle = kernel.OpenProcess(0x1000, False, pid)
        if not handle:
            continue
        try:
            size = ctypes.c_ulong(1024)
            buffer = ctypes.create_unicode_buffer(1024)
            if kernel.QueryFullProcessImageNameW(ctypes.c_void_p(handle), 0, buffer, ctypes.byref(size)):
                paths.append(buffer.value)
        finally:
            kernel.CloseHandle(ctypes.c_void_p(handle))
    return paths


def game_running():
    for path in process_paths():
        low = path.replace("/", "\\").casefold()
        if low.endswith(("\\bin\\cognac.exe", "\\bin\\victoriaengine.exe", "\\leonida.exe", "\\leonida_sm.exe")):
            return True
    return False


def wait_pid(pid, seconds):
    if os.name != "nt":
        return True
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.restype = ctypes.c_void_p
    handle = kernel.OpenProcess(0x00100000, False, int(pid))
    if not handle:
        return True
    try:
        return kernel.WaitForSingleObject(ctypes.c_void_p(handle), int(seconds * 1000)) == 0
    finally:
        kernel.CloseHandle(ctypes.c_void_p(handle))


def end_tree(process):
    if process is None or process.poll() is not None:
        return
    if os.name == "nt":
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(process.pid)], capture_output=True, timeout=30,
                       creationflags=0x08000000)
    else:
        process.kill()


def message(text, error=False):
    if os.name == "nt":
        ctypes.windll.user32.MessageBoxW(None, text, "Cognac", 0x10 if error else 0x40)


# ---------------------------------------------------------------- the update

def write_result(root, data):
    data = dict(data, time=time.time())
    path = Path(root) / ".ve-update-result.json"
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data, ensure_ascii=False), encoding="utf8")
    os.replace(tmp, path)


def wait_healthy(process, health, version, seconds=HEALTH_SECONDS):
    """True once the new launcher wrote `health` with its version; False when it ended first or the time ran out."""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if health.is_file():
            try:
                data = json.loads(health.read_text(encoding="utf8"))
                if data.get("version") == version and not data.get("module_errors"):
                    return True
                if data.get("version") == version:
                    return False
            except (OSError, ValueError):
                pass
        if process.poll() is not None and not health.is_file():
            return False
        time.sleep(0.5)
    return False


def trim_backups(root):
    folder = root / "backup"
    if not folder.is_dir():
        return
    olds = sorted((p for p in folder.iterdir() if p.is_dir() and p.name.startswith("launcher-")),
                  key=lambda p: p.stat().st_mtime, reverse=True)
    for old in olds[BACKUPS_KEPT:]:
        shutil.rmtree(old, ignore_errors=True)


def main(root, pid, sha, version, *flags):
    health_check = "--health" in flags
    if not wait_pid(pid, 90):
        raise TimeoutError("Server did not exit")
    root = Path(root).resolve(strict=True)
    if program(root) is None or (root / ".git").exists():
        raise ValueError("Expected a portable launcher")
    former = listed_files(root)
    old_version = version_of(root / "launcher" / "cognac" / "backend" / "common.py") or "unknown"
    waited = 0
    while game_running():
        if waited >= GAME_WAIT_SECONDS:
            write_result(root, {"ok": False, "from": old_version, "to": version, "rolled_back": False,
                                "error": "The game is running: the update was postponed, nothing was changed."})
            subprocess.Popen([str(program(root))], cwd=root)
            return
        time.sleep(2)
        waited += 2
    stamp = time.strftime("%Y%m%d-%H%M%S")
    with tempfile.TemporaryDirectory(dir=root, prefix=".ve-upgrade-") as tmp:
        stage = Path(tmp)
        package = Path(__file__).with_name("release.zip")
        files = unpack(package, stage, sha, version)
        # Staged copies are private to a single update job. Backups live in the installation.
        if package.parent.name.startswith("CognacUpdate-"):
            try:
                package.unlink()
            except OSError:
                pass
        backup = root / "backup" / f"launcher-{old_version}-{stamp}"
        backup.mkdir(parents=True, exist_ok=True)
        journal = root / JOURNAL
        if backup.resolve() != backup: raise ValueError("Unexpected link in backup path")
        record(journal, dict(backup=backup.name, pid=os.getpid()), "x")
        done = apply(root, stage, files, backup, journal)
        retire(root, former, set(files), backup, done, journal)
    if not health_check:
        journal.unlink()
        write_result(root, {"ok": True, "from": old_version, "to": version, "rolled_back": False})
        subprocess.Popen([str(program(root))], cwd=root)
        trim_backups(root)
        return
    token = secrets.token_hex(8)
    health = root / f".ve-update-health-{token}.json"
    env = dict(os.environ, COGNAC_UPDATE_HEALTH=str(health))
    process = None
    try:
        process = subprocess.Popen([str(program(root))], cwd=root, env=env)
        healthy = wait_healthy(process, health, version)
    except OSError:
        healthy = False
    health.unlink(missing_ok=True)
    if healthy:
        journal.unlink()
        write_result(root, {"ok": True, "from": old_version, "to": version, "rolled_back": False})
        trim_backups(root)
        return
    if process is not None: end_tree(process)
    time.sleep(1.0)
    restore(done)
    journal.unlink()
    write_result(root, {"ok": False, "from": old_version, "to": version, "rolled_back": True,
                        "error": f"Launcher {version} did not start; version {old_version} was put back."})
    subprocess.Popen([str(program(root))], cwd=root)
    message(f"Cognac Launcher {version} did not start. Version {old_version} was restored.\n"
            f"Backup: {backup}", error=True)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--recover":
        print("Restored files:", recover(sys.argv[2]))
        sys.exit(0)
    try:
        main(*sys.argv[1:])
    except Exception:
        Path(__file__).with_name("error.log").write_text(traceback.format_exc(), encoding="utf8")
        try:
            if len(sys.argv) > 4:
                write_result(Path(sys.argv[1]), {"ok": False, "to": sys.argv[4], "rolled_back": False,
                                                 "error": traceback.format_exc(limit=1)[-400:]})
        except Exception:
            pass
        try:    # whatever failed, the launcher the user had comes back
            if len(sys.argv) > 1 and program(sys.argv[1]):
                subprocess.Popen([str(program(sys.argv[1]))], cwd=sys.argv[1])
        except Exception:
            pass
        message("Update failed. See " + str(Path(__file__).with_name("error.log")), error=True)
