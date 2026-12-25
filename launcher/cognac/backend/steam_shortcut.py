"""Create one Steam non-library shortcut, only at the player's request.

Keep the original binary KeyValues bytes and insert one object before the
closing marker. Unknown encodings fail closed. Only edit while Steam is off.
"""
from __future__ import annotations

import os
from pathlib import Path
import re
import struct
import subprocess
import tempfile
import threading
import time
import zlib

import cognac_common as common

HEADER = b"\0shortcuts\0"
MAX_BYTES = 16 << 20
PENDING = "steam-pending"
NAME = "Cognac City"
_lock = threading.RLock()


def error(en, ru):
    return common.ApiError(ru if common.language() == "ru" else en, status=409)


def _parse(data):
    """Return insertion offset, numeric keys, and the fields needed for deduplication."""
    if not data.startswith(HEADER) or len(data) > MAX_BYTES:
        raise ValueError("header")
    pos, fields = len(HEADER), 0

    def string():
        nonlocal pos
        end = data.index(b"\0", pos)
        value = data[pos:end]
        pos = end + 1
        return value

    def obj(depth):
        nonlocal pos, fields
        items = {}
        if depth > 12:
            raise ValueError("depth")
        while pos < len(data):
            kind = data[pos]
            pos += 1
            if kind == 8:
                return items
            fields += 1
            if fields > 250000:
                raise ValueError("fields")
            key = string().lower()
            if key in items or (depth == 0 and not re.fullmatch(rb"[0-9]{1,8}", key)):
                raise ValueError("key")
            if kind == 0:
                items[key] = obj(depth + 1)
            elif kind == 1:
                items[key] = string()
            elif kind in (2, 3, 4, 6, 7, 10):
                size = 8 if kind in (7, 10) else 4
                items[key] = data[pos:pos+size]
                pos += size
            else:
                raise ValueError("type")
        raise ValueError("truncated")

    entries = obj(0)
    if data[pos:] != b"\x08" or any(not isinstance(v, dict) for v in entries.values()):
        raise ValueError("trailing data")
    return pos - 1, entries


def _target(root):
    exe = root / "CognacLauncher.exe"
    options = "--play"
    if not exe.is_file():
        app = root / "launcher/desktop"
        exe = app / "node_modules/electron/dist/electron.exe"
        options = f'"{app}" --play'
        if not exe.is_file() or not (app / "main.cjs").is_file():
            raise error("Desktop launcher not found.", "Не найден исполняемый файл Cognac Desktop.")
    return f'"{exe}"', options


def append(data, root):
    offset, entries = _parse(data)
    exe, options = _target(root)
    appid = struct.pack("<I", zlib.crc32((exe + NAME).encode("utf-8")) | 0x80000000)
    for entry in entries.values():
        if (entry.get(b"exe", b"").strip(b'"').lower() == exe.encode().strip(b'"').lower()
                and entry.get(b"launchoptions", b"").strip() == options.encode()):
            return None
        if entry.get(b"appid") == appid:
            raise ValueError("appid collision")
    index = max(map(int, entries), default=-1) + 1
    record = bytearray(b"\0" + str(index).encode() + b"\0\x02appid\0" + appid)
    for key, value in (("AppName", NAME), ("Exe", exe), ("StartDir", f'"{root}"'),
                       ("icon", str(root / "launcher/cognac/web/img/desktop.ico")),
                       ("ShortcutPath", ""), ("LaunchOptions", options)):
        record.extend(b"\x01" + key.encode() + b"\0" + value.encode() + b"\0")
    for field in ("IsHidden", "AllowDesktopConfig", "AllowOverlay", "OpenVR", "Devkit"):
        record.extend(b"\x02" + field.encode() + b"\0" + struct.pack("<I", int(field.startswith("Allow"))))
    record.extend(b"\x01DevkitGameID\0\0\x02DevkitOverrideAppID\0" + bytes(4))
    record.extend(b"\x02LastPlayTime\0" + bytes(4) + b"\x01FlatpakAppID\0\0\0tags\0\x08\x08")
    result = data[:offset] + record + data[offset:]
    _parse(result)
    return result


def _registry(sub, key):
    if os.name == "nt":
        import winreg
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Valve\Steam" + sub) as handle:
                return winreg.QueryValueEx(handle, key)[0]
        except OSError:
            pass
    return None


def profiles():
    steam = _registry("", "SteamPath")
    if not steam or not Path(steam).is_absolute() or not (Path(steam) / "steam.exe").is_file():
        return {}, None
    base = Path(steam).resolve() / "userdata"
    found = {}
    if base.is_dir() and base.resolve() == base:
        for user in base.iterdir():
            folder = user / "config"
            if (re.fullmatch("[1-9][0-9]{0,9}", user.name) and int(user.name) <= 0xffffffff
                    and folder.is_dir() and folder.resolve() == folder):
                found[user.name] = folder / "shortcuts.vdf"
    active = str(_registry(r"\ActiveProcess", "ActiveUser"))
    return found, active if active in found else next(iter(found)) if len(found) == 1 else None


def running():
    exe = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32/tasklist.exe"
    proc = subprocess.run([str(exe), "/FI", "IMAGENAME eq steam.exe", "/NH", "/FO", "CSV"],
                          stdin=subprocess.DEVNULL, capture_output=True, timeout=6, creationflags=common.NO_WINDOW)
    if proc.returncode or not proc.stdout.strip() or proc.stderr.strip():
        raise OSError("tasklist")
    return b'"steam.exe"' in proc.stdout.lower()


def _read(path):
    if path.resolve() != path:
        raise ValueError("path")
    try:
        with path.open("rb") as f:
            return f.read(MAX_BYTES + 1)
    except FileNotFoundError:
        return None


def save(path, root):
    old = _read(path)
    new = append(HEADER + b"\x08\x08" if old is None else old, root)
    if new is None:
        return "present"
    if running():
        return "queued"
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".cognac-", delete=False) as out:
        temp = Path(out.name)
    try:
        temp.write_bytes(new)
        if old is not None:
            backup = path.with_name(f"shortcuts.vdf.cognac-{time.time_ns()}.bak")
            with backup.open("xb") as copy:
                copy.write(old)
        if running():
            return "queued"
        if _read(path) != old:
            raise ValueError("changed")
        os.replace(temp, path)
    finally:
        temp.unlink(missing_ok=True)
    return "added"


def _pending(ctx):
    record = ctx.read_json(PENDING, {})
    return record.get("account") if isinstance(record, dict) else None


def request(ctx, body=None, *, retry=False):
    with _lock:
        if not ctx.can_run or ctx.isolated:
            if body is None:
                return {"status": "preview", "accounts": [], "active": None}
            raise error("Steam is unavailable in preview.", "Steam недоступен в режиме просмотра.")
        try:
            pending = _pending(ctx)
            if body is not None and body.get("action") == "cancel":
                ctx.write_json(PENDING, {})
                return {"status": "cancelled"}
            if retry and (not pending or running()):
                return None
            if body is None and pending:
                return {"status": "queued", "accounts": [], "active": None}
            choices, active = profiles()
            if body is None:
                return {"status": "ready", "accounts": sorted(choices), "active": active}
            if body.get("action") != "add":
                raise common.ApiError("Invalid action")
            account = pending if retry else body.get("account") or active
            if not choices:
                raise error("Open Steam and sign in first.", "Откройте Steam и войдите в аккаунт.")
            if not isinstance(account, str) or account not in choices or (pending and pending != account):
                raise error("Select a Steam account.", "Выберите аккаунт Steam.")
            root = Path(getattr(ctx, "app_root", None) or ctx.repo).resolve()
            _target(root)
            result = "queued" if running() else save(choices[account], root)
            if result == "queued":
                if not pending:
                    ctx.write_json(PENDING, {"account": account})
            elif pending:
                ctx.write_json(PENDING, {})
            return {"status": result}
        except (ValueError, AttributeError, OSError, subprocess.SubprocessError) as exc:
            raise error("Could not safely edit Steam shortcuts. Exit Steam and retry.",
                        "Не удалось безопасно записать ярлык. Полностью закройте Steam и повторите.") from exc


def poll(ctx):
    if not ctx.can_run or ctx.isolated or not _pending(ctx):
        return
    try:
        result = request(ctx, {"action": "add"}, retry=True)
    except common.ApiError as exc:
        with _lock:
            ctx.write_json(PENDING, {})
        ctx.toast(str(exc), "bad")
        result = {"status": "failed"}
    if result and result["status"] != "queued":
        if result["status"] != "failed":
            ctx.toast("Cognac City добавлен в Steam" if common.language() == "ru" else "Cognac City added to Steam", "ok")
        ctx.bus.publish("steam", result)

