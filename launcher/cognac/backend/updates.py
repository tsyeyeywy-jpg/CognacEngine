"""Cognac updates: the launcher and the City runtime from signed GitHub releases. Standard library only.

What a release carries (tools/make_release.py builds it, docs in AUTOUPDATE.md):

    Cognac-<L>-win64-portable.zip              the launcher
    VictoriaEngine-<L>-win64-portable.zip      the same launcher in the layout launcher 1.3.0 installs by itself
                                               (the bridge from the former name; nothing here reads it)
    Cognac-runtime-<R>-win64.zip               the runtime, under runtime/, with runtime/SHA256SUMS.txt
    Cognac-<L>-with-runtime-<R>-win64.zip      both, for a first installation
    update-manifest.json                               versions, sizes, SHA-256, compatibility, changes
    update-manifest.sig                                "ed25519 <key id> <base64 signature>" of the manifest's bytes

A manifest is trusted only when its signature verifies with a key of update_keys.json (beside this file); every
archive is then checked against the manifest's size and SHA-256 before anything is unpacked, and every unpacked file
against the SHA256SUMS.txt inside the archive. A download URL must be one of this repository's release assets.

The check never delays the launcher: the first runs on a thread some seconds after the start, then every
`interval_min` minutes (30-60) while automatic checks are on. GitHub's API is asked with the ETag of the last answer
(a 304 costs nothing of the hourly limit of 60); when it refuses for its limit, the latest stable release's manifest
is read from github.com/<repo>/releases/latest/download/ (not the API). Without a network the last verified manifest
stays shown.

The runtime is updated in this process (the game must not run, and the runtime's logs\\runtime.lock is held while
files move): files are staged on the runtime's own drive, the files they replace go to backup\\runtime-<version>-<time>
with a rollback.json, user files are never replaced (user.env, user.ps1, game-dir.txt, controls.ini, options.ini,
cognac-settings.json is merged, data\\, cache\\, logs\\, mods\\, profiles\\, backup\\, screenshots\\ are never
touched), and the new executable must answer --version with the new version before the update counts as done;
otherwise everything is put back. The launcher is updated by update_worker.py in a private copy of the bundled Python
after the launcher exits; it starts the new launcher and puts the old one back if the new one does not report itself
started within two minutes.
"""
from __future__ import annotations

import base64
import binascii
import contextlib
import hashlib
import importlib.util
import json
import os
import random
import re
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import traceback
import urllib.error
import urllib.request
import zipfile
from pathlib import Path


def _common():
    """backend/common.py under the one name every module shares (`python -I` leaves this folder off sys.path)."""
    module = sys.modules.get("cognac_common")
    if module is None:
        path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "common.py")
        spec = importlib.util.spec_from_file_location("cognac_common", path)
        module = importlib.util.module_from_spec(spec)
        sys.modules["cognac_common"] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            sys.modules.pop("cognac_common", None)
            raise
    return module


common = _common()
ApiError = common.ApiError
Msg, tr = common.Msg, common.tr
HERE = Path(__file__).resolve().parent
ed25519 = common.load_by_path("cognac_ed25519", str(HERE / "ed25519.py"))

REPO = "tsyeyeywy-jpg/CognacEngine"
API_RELEASES = f"https://api.github.com/repos/{REPO}/releases?per_page=20"
DOWNLOAD_PREFIX = f"https://github.com/{REPO}/releases/download/"
LATEST_DOWNLOAD = f"https://github.com/{REPO}/releases/latest/download/"
MANIFEST_NAME = "update-manifest.json"
SIGNATURE_NAME = "update-manifest.sig"
KEYS_FILE = HERE / "update_keys.json"
SETTINGS_FILE = "updates"
CACHE_FILE = "updates-cache"
CHANNELS = ("stable", "beta", "nightly", "experimental")
DEFAULTS = {"auto": True, "auto_install": True, "prefetch": False, "channel": "stable", "interval_min": 45, "snoozed": {}, "pending_runtime": None}
FIRST_CHECK_DELAY = 3.0           # seconds after the start: the launcher's window is up by then
NETWORK_TIMEOUT = 12.0
ATTEMPTS = 3
MANIFEST_LIMIT = 256 << 10
LAUNCHER_LIMIT = 240 << 20
RUNTIME_LIMIT = 512 << 20
UNPACKED_LIMIT = 1536 << 20
ENTRY_LIMIT = 30000
SPACE_MARGIN = 128 << 20
RUNTIME_BACKUPS_KEPT = 3
HEALTH_SECONDS = 120

# Built-in identities of published runtime executables, by version: an installed runtime whose
# bin\Cognac.exe has one of these hashes is an official build (a manifest adds its own known_builds).
KNOWN_RUNTIME_BUILDS = {
    "1.4.0.3": "ea6e72d24e17a4ecb44504811ba1ab98a16e7ff736507265fdb5a5804965df89",
    "1.4.0.0": "94ad294b7a4fdb47ebf05319073549c7acb82110f4cf33dd13103f7660718904",
    "1.3.1.5": "783827acd7fcc43d9f940bf34c74ed3e1b7b9eed624ea9b3c4392f373a2fcca7",
}
# What a runtime update installs at most and never touches: the user's own files and folders.
USER_FILES = ("user.env", "user.ps1", "game-dir.txt", "controls.ini", "options.ini")
MERGED_FILES = ("cognac-settings.json",)
USER_DIRS = ("data", "cache", "logs", "mods", "profiles", "backup", "screenshots")
RUNTIME_REQUIRED = ("bin/Cognac.exe", "bin/launch.ps1", "cognac-runtime.json", "SHA256SUMS.txt")

_HEX64 = re.compile(r"[0-9a-f]{64}")
_VERSION = re.compile(r"v?(\d{1,6}(?:\.\d{1,6}){0,3})(?:-([0-9A-Za-z][0-9A-Za-z.-]{0,31}))?")
_WIN_RESERVED = re.compile(r"(?i)(con|aux|prn|nul|com[1-9]|lpt[1-9])")

_check_lock = threading.Lock()
_state_lock = threading.Lock()
_install_lock = threading.Lock()
_stop = threading.Event()
_recheck = threading.Event()
_thread: threading.Thread | None = None
_state: dict = {}
_hash_cache: dict = {}

# The network, replaceable by the tests (an object with open(request, timeout) -> response).
_OPEN = urllib.request.urlopen


class Offline(Exception):
    """No answer from the network: no connection, a name that does not resolve, a timeout."""


class RateLimited(Exception):
    """GitHub's API refused for its hourly limit; `until` is when it allows again (unix seconds)."""

    def __init__(self, until: float):
        super().__init__(f"rate limited until {until:.0f}")
        self.until = until


class UpdateError(Exception):
    """A release that cannot be used (its text is for the user)."""


# ---------------------------------------------------------------- versions

def parse_version(text: object) -> tuple:
    """A comparable key of '1.3.1.5', 'v1.4.0', '1.4.0-rc.2' (four numbers, missing ones 0; a pre-release sorts below
    its release). ValueError for anything else."""
    if not isinstance(text, str):
        raise ValueError(f"not a version: {text!r}")
    found = _VERSION.fullmatch(text.strip())
    if not found:
        raise ValueError(f"not a version: {text!r}")
    numbers = [int(n) for n in found.group(1).split(".")]
    numbers += [0] * (4 - len(numbers))
    pre = found.group(2)
    if pre is None:
        return (*numbers, 1, ())
    parts = tuple((0, int(p), "") if p.isdigit() else (1, 0, p) for p in pre.split("."))
    return (*numbers, 0, parts)


def compare_versions(a: str, b: str) -> int:
    """-1, 0 or 1 as `a` is older than, the same as or newer than `b` (1.4.0 == 1.4.0.0)."""
    ka, kb = parse_version(a), parse_version(b)
    return (ka > kb) - (ka < kb)


def is_version(text: object) -> bool:
    try:
        parse_version(text)
        return True
    except ValueError:
        return False


# ---------------------------------------------------------------- files

def sha256_file(path: Path, chunk: int = 1 << 20) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as stream:
        for block in iter(lambda: stream.read(chunk), b""):
            digest.update(block)
    return digest.hexdigest()


def cached_sha256(path: Path) -> str:
    st = path.stat()
    key = (str(path), st.st_size, st.st_mtime_ns)
    found = _hash_cache.get(key)
    if found is None:
        found = sha256_file(path)
        if len(_hash_cache) > 4096:
            _hash_cache.clear()
        _hash_cache[key] = found
    return found


def safe_name(name: str) -> bool:
    """A relative archive path that names a file inside the folder it is unpacked to, on Windows."""
    if not isinstance(name, str) or not name or name.startswith("/") or "\\" in name or ":" in name:
        return False
    for part in name.split("/"):
        if part in ("", ".", "..") or part.endswith((" ", ".")) or re.search(r'[<>:"\\|?*\x00-\x1f]', part):
            return False
        if _WIN_RESERVED.fullmatch(part.split(".")[0]):
            return False
    return True


def read_sums(text: str) -> dict:
    """SHA256SUMS.txt ("<64 hex>  <relative path>" lines) as {path: hash}; ValueError when a line is not one."""
    sums, seen = {}, set()
    for line in text.splitlines():
        if not line.strip():
            continue
        digest, sep, name = line.partition("  ")
        name = name.strip()
        if not sep or not _HEX64.fullmatch(digest.strip().lower()) or not safe_name(name):
            raise ValueError("invalid checksum list")
        if name.casefold() in seen:
            raise ValueError("a file is listed twice in the checksum list")
        seen.add(name.casefold())
        sums[name] = digest.strip().lower()
    return sums


def within(root: Path, rel: str) -> Path:
    """root/rel, refused when it leaves root (a link, a .. part)."""
    target = root.joinpath(*rel.split("/"))
    resolved_root = root.resolve()
    if not target.resolve().is_relative_to(resolved_root) or target.is_symlink():
        raise UpdateError(tr('A path leaves the installation folder: {0}', rel))
    return target


def free_bytes(path: Path) -> int:
    probe = path
    while not probe.exists() and probe.parent != probe:
        probe = probe.parent
    return shutil.disk_usage(probe).free


def require_space(path: Path, need: int) -> None:
    free = free_bytes(path)
    if free < need + SPACE_MARGIN:
        raise UpdateError(tr('Not enough free disk space on {0}: {1} MB needed, {2} MB free.',
                             str(path.anchor or path), (need + SPACE_MARGIN) >> 20, free >> 20))


# ---------------------------------------------------------------- the network

def http_get(url: str, headers: dict | None = None, limit: int = MANIFEST_LIMIT,
             timeout: float = NETWORK_TIMEOUT) -> tuple[int, dict, bytes]:
    """(status, headers in lower case, body) of a GET; 304 and HTTP errors are answers, not exceptions. Offline for
    no connection. Only https:// and only within `limit` bytes."""
    if not url.startswith("https://"):
        raise UpdateError(Msg('Only HTTPS addresses are used for updates.'))
    request = urllib.request.Request(url, headers={"User-Agent": "Cognac-Launcher/" + common.VERSION,
                                                   "Accept": "application/vnd.github+json, */*", **(headers or {})})
    try:
        with _OPEN(request, timeout=timeout) as answer:
            final = getattr(answer, "url", url) or url
            if not str(final).startswith("https://"):
                raise UpdateError(Msg('Only HTTPS addresses are used for updates.'))
            body = answer.read(limit + 1)
            if len(body) > limit:
                raise UpdateError(Msg('The update server sent more than expected.'))
            return getattr(answer, "status", 200), {k.lower(): v for k, v in answer.headers.items()}, body
    except urllib.error.HTTPError as err:
        heads = {k.lower(): v for k, v in (err.headers.items() if err.headers else [])}
        try:
            body = err.read(64 << 10)
        except Exception:
            body = b""
        finally:
            with contextlib.suppress(Exception):
                err.close()
        return err.code, heads, body
    except (urllib.error.URLError, socket.timeout, TimeoutError, ConnectionError, OSError) as err:
        raise Offline(str(getattr(err, "reason", err))) from None


def _rate_limit_until(status: int, heads: dict) -> float | None:
    if status not in (403, 429):
        return None
    if status == 403 and heads.get("x-ratelimit-remaining") not in ("0", None) and "retry-after" not in heads:
        return None
    now = time.time()
    try:
        if "retry-after" in heads:
            return now + max(1, int(heads["retry-after"]))
        return max(now + 60, float(heads.get("x-ratelimit-reset", now + 900)))
    except ValueError:
        return now + 900


def with_retries(fn, attempts: int = ATTEMPTS, first_delay: float = 1.0, stop: threading.Event | None = None):
    """fn() again after Offline, with 1, 2, 4... s between tries; the last Offline is raised."""
    delay = first_delay
    for attempt in range(attempts):
        try:
            return fn()
        except Offline:
            if attempt == attempts - 1:
                raise
            if stop is not None and stop.wait(delay):
                raise
            if stop is None:
                time.sleep(delay)
            delay *= 2
    raise AssertionError("unreachable")


def download(url: str, dest: Path, size: int, sha256: str, progress=None, limit: int = RUNTIME_LIMIT,
             attempts: int = ATTEMPTS) -> None:
    """The asset at `url` into `dest`, exactly `size` bytes whose SHA-256 is `sha256`; progress(done, total, speed,
    eta) as it arrives. Tried again (from the start) after a network error. UpdateError when it is not the file."""
    if not url.startswith(DOWNLOAD_PREFIX):
        raise UpdateError(Msg('The download address is not a Cognac release.'))
    if size <= 0 or size > limit:
        raise UpdateError(Msg('The release archive is larger than allowed.'))

    def once():
        digest = hashlib.sha256()
        done = 0
        began = time.monotonic()
        request = urllib.request.Request(url, headers={"User-Agent": "Cognac-Launcher/" + common.VERSION})
        try:
            with _OPEN(request, timeout=45) as answer, open(dest, "wb") as out:
                if not str(getattr(answer, "url", url) or url).startswith("https://"):
                    raise UpdateError(Msg('Only HTTPS addresses are used for updates.'))
                while True:
                    block = answer.read(1 << 18)
                    if not block:
                        break
                    done += len(block)
                    if done > size:
                        raise UpdateError(Msg('The update server sent more than expected.'))
                    digest.update(block)
                    out.write(block)
                    if progress is not None:
                        spent = max(time.monotonic() - began, 1e-3)
                        speed = done / spent
                        progress(done, size, speed, (size - done) / speed if speed > 0 else None)
        except urllib.error.HTTPError as err:
            with contextlib.suppress(Exception):
                err.close()
            raise UpdateError(tr('The release server answered HTTP {0}.', err.code)) from None
        except (urllib.error.URLError, socket.timeout, TimeoutError, ConnectionError) as err:
            raise Offline(str(getattr(err, "reason", err))) from None
        if done != size:
            raise Offline(f"{done} of {size} bytes")
        if digest.hexdigest() != sha256:
            raise UpdateError(Msg('The downloaded archive does not match its SHA-256: it was not installed.'))

    with_retries(once, attempts=attempts)


# ---------------------------------------------------------------- the manifest

def trusted_keys(ctx=None) -> list[dict]:
    """The keys a manifest may be signed with: [{"id", "public" (32 bytes)}]. Tests may set ctx.update_keys."""
    keys = getattr(ctx, "update_keys", None) if ctx is not None else None
    if keys is None:
        data = common.read_json_file(str(KEYS_FILE), {})
        keys = data.get("keys", []) if isinstance(data, dict) else []
    found = []
    for key in keys if isinstance(keys, list) else []:
        try:
            public = bytes.fromhex(key["public"])
            if len(public) == 32 and key_id(public) == key.get("id", key_id(public)):
                found.append({"id": key_id(public), "public": public})
        except (KeyError, TypeError, ValueError):
            continue
    return found


def key_id(public: bytes) -> str:
    return hashlib.sha256(public).hexdigest()[:16]


def signature_line(seed: bytes, raw: bytes) -> str:
    """The update-manifest.sig line of `raw` signed by the private key `seed` (tools/release_sign.py)."""
    public = ed25519.public_key(seed)
    return f"ed25519 {key_id(public)} {base64.b64encode(ed25519.sign(seed, raw)).decode()}\n"


def verify_signature(raw: bytes, signature_text: str, keys: list[dict]) -> str:
    """The id of the trusted key whose signature of `raw` is in `signature_text`; UpdateError otherwise."""
    if not keys:
        raise UpdateError(Msg('No update signing key is configured in this launcher: updates cannot be verified.'))
    by_id = {k["id"]: k["public"] for k in keys}
    for line in signature_text.splitlines()[:8]:
        parts = line.split()
        if len(parts) != 3 or parts[0] != "ed25519" or parts[1] not in by_id:
            continue
        try:
            signature = base64.b64decode(parts[2], validate=True)
        except (binascii.Error, ValueError):
            continue
        if ed25519.verify(by_id[parts[1]], raw, signature):
            return parts[1]
    raise UpdateError(Msg('The update manifest signature is not valid: the release was ignored.'))


def _asset(entry: object, name: str, limit: int) -> dict:
    if not isinstance(entry, dict):
        raise ValueError("asset missing")
    url, size, digest = entry.get("url"), entry.get("size"), str(entry.get("sha256", "")).lower()
    if entry.get("name") != name:
        raise ValueError(f"asset name {entry.get('name')!r}, expected {name}")
    if not isinstance(url, str) or not url.startswith(DOWNLOAD_PREFIX) or not url.endswith("/" + name):
        raise ValueError(f"asset url of {name}")
    if not re.fullmatch(re.escape(DOWNLOAD_PREFIX) + r"[A-Za-z0-9._-]{1,64}/" + re.escape(name), url):
        raise ValueError(f"asset url of {name}")
    if not isinstance(size, int) or isinstance(size, bool) or not 0 < size <= limit:
        raise ValueError(f"asset size of {name}")
    if not _HEX64.fullmatch(digest):
        raise ValueError(f"asset sha256 of {name}")
    return {"name": name, "url": url, "size": size, "sha256": digest}


def validate_manifest(data: object) -> dict:
    """The manifest as the launcher uses it; UpdateError for one that is not a valid format-1 manifest."""
    try:
        if not isinstance(data, dict) or data.get("format") != 1 or data.get("product") not in ("Cognac", "VictoriaEngine"):
            raise ValueError("format")
        channel = data.get("channel")
        if channel not in CHANNELS:
            raise ValueError("channel")
        tag = data.get("tag")
        if not isinstance(tag, str) or not re.fullmatch(r"[A-Za-z0-9._-]{1,64}", tag):
            raise ValueError("tag")
        out = {"format": 1, "channel": channel, "tag": tag, "released": str(data.get("released", ""))[:40],
               "notes_url": None, "launcher": None, "runtime": None, "bundle": None, "components": {},
               "caches": {}, "changes": {}}
        notes = data.get("notes_url")
        if isinstance(notes, str) and notes.startswith(f"https://github.com/{REPO}/"):
            out["notes_url"] = notes
        launcher = data.get("launcher")
        if launcher is not None:
            version = launcher.get("version")
            parse_version(version)
            minimum = launcher.get("min_version_for_update", "0")
            parse_version(minimum)
            out["launcher"] = {"version": version, "min_version_for_update": minimum,
                               "asset": _asset(launcher.get("asset"), f"Cognac-{version}-win64-portable.zip",
                                               LAUNCHER_LIMIT)}
        if launcher is not None and launcher.get("desktop") is True:
            out["launcher"]["desktop"] = True
        runtime = data.get("runtime")
        if runtime is not None:
            version = runtime.get("version")
            parse_version(version)
            min_launcher = runtime.get("min_launcher", "0")
            parse_version(min_launcher)
            exe = str(runtime.get("exe_sha256", "")).lower()
            if not _HEX64.fullmatch(exe):
                raise ValueError("runtime exe_sha256")
            known = runtime.get("known_builds", {})
            if not isinstance(known, dict) or not all(is_version(k) and isinstance(v, str) and _HEX64.fullmatch(v.lower())
                                                      for k, v in known.items()):
                raise ValueError("runtime known_builds")
            out["runtime"] = {"version": version, "min_launcher": min_launcher, "exe_sha256": exe,
                              "known_builds": {k: v.lower() for k, v in known.items()},
                              "asset": _asset(runtime.get("asset"), f"Cognac-runtime-{version}-win64.zip",
                                              RUNTIME_LIMIT)}
        if out["launcher"] is None and out["runtime"] is None:
            raise ValueError("neither launcher nor runtime")
        bundle = data.get("bundle")
        if bundle is not None and out["launcher"] and out["runtime"]:
            out["bundle"] = _asset(bundle, f"Cognac-{out['launcher']['version']}-with-runtime-"
                                           f"{out['runtime']['version']}-win64.zip", LAUNCHER_LIMIT + RUNTIME_LIMIT)
        components = data.get("components", {})
        if isinstance(components, dict):
            catalog = str(components.get("catalog_sha256", "")).lower()
            out["components"] = {"catalog_sha256": catalog if _HEX64.fullmatch(catalog) else None,
                                 "items": [str(x)[:64] for x in components.get("items", [])][:32]
                                 if isinstance(components.get("items"), list) else []}
        caches = data.get("caches", {})
        if isinstance(caches, dict):
            out["caches"] = {"pipeline_format": caches.get("pipeline_format") if isinstance(
                                 caches.get("pipeline_format"), int) else None,
                             "reset_pipelines": caches.get("reset_pipelines") is True,
                             "translator": str(caches.get("translator", ""))[:80]}
        changes = data.get("changes", {})
        if isinstance(changes, dict):
            for lang, items in changes.items():
                if lang in ("en", "ru") and isinstance(items, list):
                    out["changes"][lang] = [str(x)[:300] for x in items if isinstance(x, str)][:30]
        return out
    except (ValueError, TypeError, AttributeError) as err:
        raise UpdateError(tr('The update manifest is not valid ({0}).', str(err))) from None


def read_manifest(raw: bytes, signature_text: str, keys: list[dict]) -> dict:
    verify_signature(raw, signature_text, keys)
    try:
        data = json.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, ValueError):
        raise UpdateError(Msg('The update manifest is not valid JSON.')) from None
    return validate_manifest(data)


# ---------------------------------------------------------------- settings and state

def load_settings(ctx) -> dict:
    data = ctx.read_json(SETTINGS_FILE, {})
    out = dict(DEFAULTS)
    if isinstance(data, dict):
        if isinstance(data.get("auto"), bool):
            out["auto"] = data["auto"]
        out["auto_install"] = data.get("auto_install", True) is True
        out["prefetch"]=data.get("prefetch") is True
        if data.get("channel") in CHANNELS:
            out["channel"] = data["channel"]
        if isinstance(data.get("interval_min"), int) and 30 <= data["interval_min"] <= 60:
            out["interval_min"] = data["interval_min"]
        if isinstance(data.get("snoozed"), dict):
            now = time.time()
            out["snoozed"] = {k: v for k, v in data["snoozed"].items()
                              if isinstance(k, str) and isinstance(v, (int, float)) and v > now}
        if isinstance(data.get("pending_runtime"), str) and is_version(data["pending_runtime"]):
            out["pending_runtime"] = data["pending_runtime"]
    return out


def save_settings(ctx, body: dict) -> dict:
    if not isinstance(body, dict):
        raise ApiError(Msg('Request not parsed: a JSON object was expected.'))

    def change(data):
        data = data if isinstance(data, dict) else {}
        if "auto_install" in body:
            data["auto_install"] = common.arg_bool(body, "auto_install")
        if "prefetch" in body:
            data["prefetch"]=common.arg_bool(body,"prefetch")
        if "auto" in body:
            data["auto"] = common.arg_bool(body, "auto")
        if "channel" in body:
            data["channel"] = common.arg_choice(body, "channel", CHANNELS)
        if "interval_min" in body:
            data["interval_min"] = common.arg_int(body, "interval_min", lo=30, hi=60)
        return data

    ctx.update_json(SETTINGS_FILE, {}, change)
    if "channel" in body:
        with _state_lock:
            _state.pop("manifest", None)
    if {"auto", "channel", "interval_min", "prefetch", "auto_install"} & body.keys():
        _recheck.set()
    return status(ctx)


def snooze(ctx, body: dict) -> dict:
    key = common.arg_str(body, "key", max_len=80)
    hours = common.arg_int(body, "hours", 24, lo=1, hi=24 * 14)

    def change(data):
        data = data if isinstance(data, dict) else {}
        snoozed = data.get("snoozed") if isinstance(data.get("snoozed"), dict) else {}
        snoozed[key] = time.time() + hours * 3600
        data["snoozed"] = {k: v for k, v in snoozed.items() if isinstance(v, (int, float)) and v > time.time()}
        return data

    ctx.update_json(SETTINGS_FILE, {}, change)
    return status(ctx)


def _set_state(**changes) -> None:
    with _state_lock:
        _state.update(changes)


def _cache(ctx) -> dict:
    data = ctx.read_json(CACHE_FILE, {})
    return data if isinstance(data, dict) else {}


def _save_cache(ctx, data: dict) -> None:
    try:
        ctx.write_json(CACHE_FILE, data)
    except OSError:
        traceback.print_exc()


# ---------------------------------------------------------------- finding the release

def _list_releases(ctx, cache: dict) -> list[dict]:
    """GitHub's releases (newest first), asked with the last ETag; RateLimited, Offline or UpdateError."""
    heads = {"X-GitHub-Api-Version": "2022-11-28"}
    if cache.get("etag") and isinstance(cache.get("releases"), list):
        heads["If-None-Match"] = cache["etag"]
    status_code, answer, body = http_get(API_RELEASES, heads, limit=4 << 20)
    until = _rate_limit_until(status_code, answer)
    if until is not None:
        raise RateLimited(until)
    if status_code == 304 and isinstance(cache.get("releases"), list):
        return cache["releases"]
    if status_code != 200:
        raise UpdateError(tr('GitHub answered HTTP {0}.', status_code))
    try:
        data = json.loads(body.decode("utf-8"))
    except (UnicodeDecodeError, ValueError):
        raise UpdateError(Msg('GitHub sent an answer that is not JSON.')) from None
    releases = []
    for item in data if isinstance(data, list) else []:
        if not isinstance(item, dict) or item.get("draft"):
            continue
        assets = {a.get("name"): a.get("browser_download_url") for a in item.get("assets", [])
                  if isinstance(a, dict) and isinstance(a.get("name"), str)}
        releases.append({"tag": str(item.get("tag_name", ""))[:64], "prerelease": bool(item.get("prerelease")),
                         "manifest": assets.get(MANIFEST_NAME), "signature": assets.get(SIGNATURE_NAME),
                         "published": str(item.get("published_at") or "")[:40]})
    cache["etag"] = answer.get("etag")
    cache["releases"] = releases
    return releases


def _fetch_manifest(manifest_url: str, signature_url: str, keys: list[dict]) -> tuple[dict, bytes, str]:
    for url in (manifest_url, signature_url):
        if not isinstance(url, str) or not (url.startswith(DOWNLOAD_PREFIX) or url.startswith(LATEST_DOWNLOAD)):
            raise UpdateError(Msg('The download address is not a Cognac release.'))
    code, _, raw = with_retries(lambda: http_get(manifest_url, limit=MANIFEST_LIMIT))
    if code != 200:
        raise UpdateError(tr('The release server answered HTTP {0}.', code))
    code, _, sig = with_retries(lambda: http_get(signature_url, limit=8 << 10))
    if code != 200:
        raise UpdateError(tr('The release server answered HTTP {0}.', code))
    text = sig.decode("ascii", "replace")
    return read_manifest(raw, text, keys), raw, text


def accepts(channel, manifest):
    return manifest["channel"]==channel or (channel=="experimental" and manifest["channel"]=="stable")


def find_manifest(ctx, channel: str, cache: dict) -> dict:
    """The newest verified manifest of `channel` (experimental includes pre-releases). Raises Offline, UpdateError."""
    keys = trusted_keys(ctx)
    now = time.time()
    rate_until = float(cache.get("rate_limited_until") or 0)
    releases = None
    if rate_until <= now:
        try:
            releases = with_retries(lambda: _list_releases(ctx, cache))
            cache.pop("rate_limited_until", None)
        except RateLimited as limited:
            cache["rate_limited_until"] = limited.until
            _set_state(rate_limited_until=limited.until)
    errors = []
    if releases is not None:
        for release in releases:
            if release["prerelease"] and channel=="stable":
                continue
            if not release.get("manifest") or not release.get("signature"):
                continue    # a release of launcher 1.3.0 or older: no signed manifest, never installed from here
            try:
                manifest, raw, sig = _fetch_manifest(release["manifest"], release["signature"], keys)
            except UpdateError as err:
                errors.append(f"{release['tag']}: {err}")
                continue
            if not accepts(channel,manifest):
                continue
            cache["manifest_raw"] = base64.b64encode(raw).decode()
            cache["manifest_sig"] = sig
            cache["manifest_channel"] = channel
            return manifest
        if errors:
            raise UpdateError(errors[0])
        raise UpdateError(Msg('No Cognac release with a signed update manifest was found.'))
    # The API's limit: the latest stable release's manifest, by its permanent address (not the API).
    if channel not in ("stable","experimental"):
        raise UpdateError("Лимит GitHub. Повторите проверку выбранного канала позже.")
    manifest, raw, sig = _fetch_manifest(LATEST_DOWNLOAD + MANIFEST_NAME, LATEST_DOWNLOAD + SIGNATURE_NAME, keys)
    if not accepts(channel,manifest): raise UpdateError("Канал манифеста не совпадает.")
    cache["manifest_raw"] = base64.b64encode(raw).decode()
    cache["manifest_sig"] = sig
    cache["manifest_channel"] = channel
    return manifest


def cached_manifest(ctx, channel: str) -> dict | None:
    """The last verified manifest of `channel`, verified again (a cache file is never trusted by itself)."""
    cache = _cache(ctx)
    if cache.get("manifest_channel") != channel or not cache.get("manifest_raw"):
        return None
    try:
        manifest=read_manifest(base64.b64decode(cache["manifest_raw"]), str(cache.get("manifest_sig", "")),trusted_keys(ctx))
        return manifest if accepts(channel,manifest) else None
    except (UpdateError, ValueError, binascii.Error):
        return None


# Desktop builds have a separate publisher. A local feed can never replace the City manifest or its trust keys.
DESKTOP_PIN = HERE / "desktop_publisher.json"
DESKTOP_FILES = {"launcher/desktop/CognacUI.exe", "launcher/desktop/resources/app/main.cjs",
                 "launcher/desktop/resources/app/preload.cjs", "launcher/cognac/backend/desktop_publisher.json"}


def desktop_index():
    return Path(os.environ.get("LOCALAPPDATA") or Path.home()) / "Cognac Desktop" / "Releases" / "desktop-release.json"


def desktop_release(include_current=False):
    index = desktop_index()
    if not index.is_file() or not DESKTOP_PIN.is_file():
        return None
    try:
        if index.stat().st_size > 8192:
            raise ValueError("size")
        pin = json.loads(DESKTOP_PIN.read_text(encoding="ascii"))
        envelope = json.loads(index.read_text(encoding="ascii"))
        raw = base64.b64decode(envelope["payload"], validate=True)
        verify_signature(raw, envelope["signature"], [{"id":pin["id"], "public":bytes.fromhex(pin["public"])}])
        data = json.loads(raw)
        version, size, digest = data["version"], data["size"], data["sha256"]
        if (data["product"] != "Cognac Desktop" or data["format"] != 1 or
                not re.fullmatch(r"[0-9]{1,5}(?:[.][0-9]{1,5}){2}", version) or
                not re.fullmatch("[a-f0-9]{64}", digest) or type(size) is not int or not 0 < size <= LAUNCHER_LIMIT):
            raise ValueError("schema")
        if not include_current and compare_versions(version, common.VERSION) <= 0:
            return None
        name = f"Cognac-{version}-win64-portable.zip"
        asset = {"size":size, "sha256":digest, "name":name}
        return {"format":1, "channel":"stable", "tag":"desktop-" + version, "released":data["released"],
                "changes":{"ru":["Обновление Cognac Desktop. Сборки City, настройки и сохранения остаются на месте."],
                           "en":["Cognac Desktop update. City builds, settings and saves stay in place."]},
                "caches":{}, "notes_url":None, "runtime":None, "desktop_source":True,
                "launcher":{"version":version, "min_version_for_update":"1.6.9", "desktop":True, "asset":asset}}
    except (KeyError, ValueError, TypeError, OSError, AttributeError) as err:
        raise UpdateError(tr("Invalid Desktop release index.")) from err


def _copy_desktop(manifest, dest, progress):
    if desktop_release() != manifest:
        raise UpdateError(tr("The Desktop release changed. Check again."))
    asset = manifest["launcher"]["asset"]
    src = desktop_index().parent / asset["name"]
    size = asset["size"]
    if not src.is_file() or src.stat().st_size != size:
        raise UpdateError(tr("Invalid Desktop release index."))
    done = 0
    with src.open("rb") as stream, dest.open("xb") as out:
        while block := stream.read(1 << 20):
            done += len(block)
            if done > size or _stop.is_set():
                raise UpdateError(tr("Automatic update deferred."))
            out.write(block)
            progress("download", done, size)
    if done != size or sha256_file(dest) != asset["sha256"]:
        raise UpdateError(tr("Invalid Desktop release index."))


def _desktop_stamp(ctx):
    if not desktop_build(ctx) or not portable(ctx):
        return None
    try:
        return desktop_index().stat().st_mtime_ns
    except OSError:
        return None


def check(ctx, manual: bool = False) -> dict:
    """Asks GitHub (see find_manifest) and returns the status. Never raises for the network: the error is in the
    status, with the last verified manifest kept. In preview (an isolated launcher) nothing asks the network."""
    if not ctx.can_run or ctx.isolated:
        return status(ctx)
    if not _check_lock.acquire(timeout=40 if manual else 0.1):
        return status(ctx)
    try:
        settings = load_settings(ctx)
        _set_state(checking=True)
        cache = _cache(ctx)
        error, offline = None, False
        manifest = None
        try:
            if _desktop_stamp(ctx) and settings["channel"] == "stable":
                manifest = desktop_release()
            if not manifest:
                manifest = find_manifest(ctx, settings["channel"], cache)
        except Offline:
            offline = True
            error = Msg('No internet connection: the last checked release is shown.')
            manifest = cached_manifest(ctx, settings["channel"])
        except UpdateError as err:
            error = str(err)
            manifest = cached_manifest(ctx, settings["channel"])
        except Exception as err:     # a check must never take the launcher down
            traceback.print_exc()
            error = tr('Internal error: {0}: {1}', type(err).__name__, err)
        cache["checked"] = time.time()
        if error is None:
            cache["ok"] = cache["checked"]
        _save_cache(ctx, cache)
        _set_state(checking=False, checked=cache["checked"], error=error, offline=offline,
                   manifest=manifest if manifest is not None else _state.get("manifest"),
                   rate_limited_until=cache.get("rate_limited_until"))
        result = status(ctx)
        # The window may be on any page. Also clear stale announcements when the channel changes.
        ctx.bus.publish("updates", result)
        return result
    finally:
        _set_state(checking=False)
        _check_lock.release()


# ---------------------------------------------------------------- what is installed

def runtime_version(root: Path) -> str | None:
    """The runtime's version: cognac-runtime.json's "version", else the first line of BUILD.txt."""
    data = common.read_json_file(str(root / "cognac-runtime.json"), {})
    if isinstance(data, dict) and is_version(data.get("version")):
        return data["version"]
    try:
        with open(root / "BUILD.txt", encoding="utf-8", errors="replace") as stream:
            first = stream.readline()
    except OSError:
        return None
    found = re.search(r"Cognac v?(\d+(?:\.\d+){1,3})", first)
    return found.group(1) if found else None


# What the published City packages call themselves after the version. Any other title is another line's.
CITY_TITLES = ("", " PERFORMANCE OVERHAUL", " CITY PERFORMANCE UPDATE")


def runtime_line(root: Path) -> str | None:
    """The name of a package of another line ("Cognac Next"): the "label" of its cognac-features.json. None for the
    stable runtime, whose file names no label (or "Cognac"), and for a package without the file."""
    try:
        data = json.loads((root / "cognac-features.json").read_bytes().decode("utf-8-sig"))
    except (OSError, ValueError):
        return None
    label = data.get("label") if isinstance(data, dict) else None
    label = label.strip()[:60] if isinstance(label, str) else ""
    # The stable City package labels itself for the selector, since 1.4.2.0 with a title after its version ("Cognac City
    # 1.4.2.4 PERFORMANCE OVERHAUL"). Do not mistake that label for a fork: such a runtime was never updated.
    version = runtime_version(root)
    if version and label in {("Cognac City " + version + title) for title in CITY_TITLES}:
        return None
    return label if label and label.casefold() != "cognac" else None


def runtime_info(root: Path | None, manifest: dict | None = None) -> dict:
    """What the folder holds: kind "official" (a published Cognac build), "local" (a Cognac build
    from source or changed), "foreign" (another runtime, or a Cognac package of another line such as Cognac Next: never
    replaced by the stable one the releases carry), "missing"."""
    names = None
    with contextlib.suppress(OSError):
        names = {name.casefold() for name in os.listdir(root)} if root is not None else None
    if root is None or not root.is_dir() or names is not None and names <= {"readme.txt"}:
        # The launcher-only archive has `runtime` with a README.txt in it: a place for a runtime, not another one.
        return {"kind": "missing", "path": str(root) if root else "", "version": None}
    data = common.read_json_file(str(root / "cognac-runtime.json"), None)
    if not isinstance(data, dict) or data.get("runtime") != "Cognac":
        return {"kind": "foreign", "path": str(root), "version": None}
    version = runtime_version(root)
    line = runtime_line(root)
    if line:
        return {"kind": "foreign", "path": str(root), "version": version, "line": line}
    exe = root / "bin" / "Cognac.exe"
    digest = None
    with contextlib.suppress(OSError):
        digest = cached_sha256(exe)
    known = dict(KNOWN_RUNTIME_BUILDS)
    if manifest and manifest.get("runtime"):
        known.update(manifest["runtime"]["known_builds"])
        known[manifest["runtime"]["version"]] = manifest["runtime"]["exe_sha256"]
    official = digest is not None and digest in known.values()
    if official:
        version = next(v for v, h in known.items() if h == digest)
    backups = list_runtime_backups(root)
    return {"kind": "official" if official else "local", "path": str(root), "version": version,
            "exe_sha256": digest, "rollback": backups[0] if backups else None}


def active_runtime_root(ctx) -> Path | None:
    runtimes = ctx.module("runtimes")
    record = None
    with contextlib.suppress(Exception):
        record = runtimes.active(ctx) if runtimes is not None else None
    if record and record.get("adapter") == "cognac-package" and record.get("path"):
        return Path(record["path"])
    return None


def app_root(ctx) -> Path:
    return Path(getattr(ctx, "app_root", None) or ctx.repo)


def install_target(ctx, root: Path | None) -> Path | None:
    """Where "Install the runtime" puts it: the chosen folder when that is gone, else `runtime` beside the launcher, or
    `runtime-cognac` when another runtime is in that one (1.3.1.5 of the former name; never replaced). None while a
    Cognac runtime is there already."""
    if root is not None:
        if runtime_info(root)["kind"] == "missing":
            return root
        if (root / "cognac-runtime.json").exists():
            return None
    beside = app_root(ctx) / "runtime"
    if (beside / "cognac-runtime.json").exists():
        return None
    if runtime_info(beside)["kind"] == "missing":
        return beside
    other = app_root(ctx) / "runtime-cognac"
    return other if runtime_info(other)["kind"] == "missing" else None


def portable(ctx) -> bool:
    root = app_root(ctx)
    return (root / "python" / "python.exe").is_file() and not (root / ".git").exists()


def _components_summary(ctx, fresh: bool = False) -> dict:
    """The Components page's verdict (nine pinned files by SHA-256), kept five minutes: status() is polled."""
    with _state_lock:
        kept = _state.get("components")
    if kept and not fresh and time.monotonic() - kept[0] < 300:
        return kept[1]
    module = ctx.module("components")
    if module is None:
        return {"available": False}
    try:
        listing = module.listing(ctx)
    except Exception:
        return {"available": False}
    items = [r for r in listing.get("items") or [] if r.get("required",not r.get("optional"))]
    summary = {"available": bool(items), "ok": sum(1 for i in items if i.get("ok")), "total": len(items),
               "missing": [i["id"] for i in items if i.get("missing")],
               "changed": [i["id"] for i in items if i.get("changed")],
               "catalog_sha256": sha256_file(HERE / "components.json") if (HERE / "components.json").is_file()
               else None}
    _set_state(components=(time.monotonic(), summary))
    return summary


def desktop_build(ctx) -> bool:
    return (app_root(ctx) / "launcher/desktop/CognacUI.exe").is_file()


def pinned_runtime(ctx, root) -> bool:
    return root is not None and root.parent.resolve() == (app_root(ctx) / "versions").resolve()


def release_history(ctx):
    """Only metadata from the last check. No network, no install URLs from the page."""
    return [{"tag": r["tag"], "published": str(r.get("published") or "")[:10],
             "prerelease": bool(r.get("prerelease"))}
            for r in _cache(ctx).get("releases", []) if isinstance(r, dict)
            and r.get("manifest") and r.get("signature")
            and re.fullmatch(r"v?[0-9][A-Za-z0-9._-]{0,63}", str(r.get("tag","")))]


def version_manifest(ctx, body):
    tag = common.arg_str(body, "tag", max_len=64)
    if not ctx.can_run or ctx.isolated or tag not in {r["tag"] for r in release_history(ctx)}:
        raise ApiError(Msg("Check for updates first."), status=409)
    base = DOWNLOAD_PREFIX + tag + "/"
    try:
        manifest, _, _ = _fetch_manifest(base + MANIFEST_NAME, base + SIGNATURE_NAME, trusted_keys(ctx))
    except (Offline, UpdateError) as exc:
        raise ApiError(str(exc) or tr("Cannot connect to GitHub."), status=502) from None
    if manifest["tag"] != tag:
        raise ApiError(tr("The tag does not match the signed manifest."), status=409)
    return manifest


def version_details(ctx, body):
    m = version_manifest(ctx, body)
    r = m.get("runtime")
    return {"tag": m["tag"], "channel": m["channel"], "changes": m["changes"],
            "version": r["version"] if r else None, "size": r["asset"]["size"] if r else None,
            "sha256": r["asset"]["sha256"] if r else None,
            "compatible": bool(r and compare_versions(common.VERSION, r["min_launcher"]) >= 0)}


def status(ctx) -> dict:
    """What the page shows. Cheap: no network (the last check's manifest)."""
    settings = load_settings(ctx)
    with _state_lock:
        state = dict(_state)
    manifest = state.get("manifest")
    if manifest is None:
        manifest = cached_manifest(ctx, settings["channel"])
        if manifest is not None:
            _set_state(manifest=manifest)
    root = active_runtime_root(ctx)
    runtime = runtime_info(root, manifest)
    target = install_target(ctx, root)
    launcher = {"current": common.VERSION, "latest": None, "available": False, "portable": portable(ctx),
                "size": None, "can_update": False, "reason": None}
    rt = {"current": runtime.get("version"), "latest": None, "available": False, "size": None,
          "kind": runtime["kind"], "path": runtime["path"] or str(target or ""), "compatible": True,
          "needs_consent": runtime["kind"] == "local", "rollback": runtime.get("rollback"),
          "install_target": str(target or ""), "can_install": target is not None}
    release = None
    if manifest is not None:
        lm, rm = manifest.get("launcher"), manifest.get("runtime")
        if lm:
            launcher.update(source="desktop" if manifest.get("desktop_source") else "github",
                            latest=lm["version"], size=lm["asset"]["size"],
                            available=compare_versions(lm["version"], common.VERSION) > 0)
            if launcher["available"]:
                if compare_versions(common.VERSION, lm["min_version_for_update"]) < 0:
                    launcher["reason"] = tr('This launcher is too old to update itself to {0}: download the release '
                                            'archive.', lm["version"])
                elif desktop_build(ctx) and not lm.get("desktop"):
                    launcher["reason"] = tr("Waiting for a Desktop release. This release requires WebView2.")
                elif not launcher["portable"]:
                    launcher["reason"] = Msg('A launcher run from a source checkout is updated with Git.')
                else:
                    launcher["can_update"] = True
        if rm:
            rt.update(latest=rm["version"], size=rm["asset"]["size"],
                      compatible=compare_versions(common.VERSION, rm["min_launcher"]) >= 0)
            if runtime["kind"] in ("official", "local"):
                rt["available"] = runtime.get("version") is None or compare_versions(
                    rm["version"], runtime["version"]) > 0
                if runtime["kind"] == "local" and runtime.get("version") and compare_versions(
                        rm["version"], runtime["version"]) == 0:
                    rt["available"] = False
            elif runtime["kind"] == "missing":
                rt["available"] = True
        release = {"tag": manifest["tag"], "channel": manifest["channel"], "released": manifest["released"],
                   "changes": manifest["changes"], "notes_url": manifest["notes_url"], "caches": manifest["caches"]}
    key = f"{launcher.get('latest')}+{rt.get('latest')}"
    snoozed = key in settings["snoozed"]
    last = _read_last_result(ctx)
    return {"auto_install": settings["auto_install"], "history": release_history(ctx),
            "pinned": pinned_runtime(ctx, root),
            "settings": {k: settings[k] for k in ("auto", "prefetch", "channel", "interval_min")},
            "checking": bool(state.get("checking")), "checked": state.get("checked") or _cache(ctx).get("checked"),
            "next_check": state.get("next_check"), "error": state.get("error"), "offline": bool(state.get("offline")),
            "rate_limited_until": state.get("rate_limited_until"),
            "keys": (1 if launcher.get("source") == "desktop" else len(trusted_keys(ctx))), "launcher": launcher, "runtime": rt, "release": release,
            "components": _components_summary(ctx), "snooze_key": key, "snoozed": snoozed,
            "pending_runtime": settings.get("pending_runtime"), "last_result": last,
            "busy": bool(getattr(ctx, "update_pending", False)) or ctx.jobs.running("updates")}


def _read_last_result(ctx) -> dict | None:
    path = app_root(ctx) / ".ve-update-result.json"
    data = common.read_json_file(str(path), None)
    if isinstance(data, dict):
        return {k: data.get(k) for k in ("ok", "from", "to", "error", "rolled_back", "time")}
    return None


def forget_result(ctx, _body=None) -> dict:
    with contextlib.suppress(OSError):
        (app_root(ctx) / ".ve-update-result.json").unlink()
    return status(ctx)


# ---------------------------------------------------------------- runtime archives

def inspect_runtime_archive(path: Path, version: str) -> dict:
    """{name: (ZipInfo, sha)} of a runtime archive's files (without the runtime/ prefix), checked against its own
    SHA256SUMS.txt list and refused when a name leaves the folder, a file is a user's, or the version differs."""
    try:
        archive = zipfile.ZipFile(path)
    except (zipfile.BadZipFile, OSError):
        raise UpdateError(Msg('The runtime archive is damaged.')) from None
    with archive:
        infos = archive.infolist()
        if len(infos) > ENTRY_LIMIT or sum(i.file_size for i in infos) > UNPACKED_LIMIT:
            raise UpdateError(Msg('The runtime archive is larger than allowed.'))
        files, seen = {}, set()
        for info in infos:
            if info.is_dir():
                continue
            prefix, _, name = info.filename.partition("/")
            if prefix != "runtime" or not safe_name(name) or name.casefold() in seen:
                raise UpdateError(tr('Unexpected path in the runtime archive: {0}', info.filename[:120]))
            seen.add(name.casefold())
            top = name.split("/")[0]
            if top in USER_DIRS or name in USER_FILES:
                raise UpdateError(tr('The runtime archive contains a user file: {0}', name))
            if info.flag_bits & 0x1:
                raise UpdateError(Msg('The runtime archive is damaged.'))
            files[name] = info
        for required in RUNTIME_REQUIRED:
            if required not in files:
                raise UpdateError(tr('The runtime archive is incomplete: {0} is missing.', required))
        try:
            sums = read_sums(archive.read(files["SHA256SUMS.txt"]).decode("utf-8"))
            meta = json.loads(archive.read(files["cognac-runtime.json"]).decode("utf-8"))
        except (ValueError, UnicodeDecodeError, zipfile.BadZipFile, OSError):
            raise UpdateError(Msg('The runtime archive is damaged.')) from None
        if set(sums) != set(files) - {"SHA256SUMS.txt"}:
            raise UpdateError(Msg('The runtime archive does not match its checksum list.'))
        if not isinstance(meta, dict) or meta.get("runtime") != "Cognac":
            raise UpdateError(Msg('The archive is not a Cognac runtime.'))
        # The version: cognac-runtime.json's "version", else BUILD.txt's first line ("Cognac v1.4.0.0 - City").
        # Packages keep cognac-runtime.json exactly {"format": 1, "runtime": "Cognac"}: launcher 1.3.0
        # recognises a runtime folder only by that exact file.
        found = meta.get("version")
        if found is None and "BUILD.txt" in files:
            try:
                first = archive.read(files["BUILD.txt"]).decode("utf-8", "replace").splitlines()[:1]
            except (zipfile.BadZipFile, OSError):
                raise UpdateError(Msg('The runtime archive is damaged.')) from None
            match = re.search(r"Cognac v?(\d+(?:\.\d+){1,3})", first[0]) if first else None
            found = match.group(1) if match else None
        if found != version:
            raise UpdateError(tr('The runtime archive is version {0}, not {1}.', found, version))
        return {name: (info, sums.get(name)) for name, info in files.items()}


def _unpack(path: Path, entries: dict, stage: Path, progress=None) -> int:
    total = sum(info.file_size for info, _ in entries.values()) or 1
    done = 0
    with zipfile.ZipFile(path) as archive:
        for name, (info, expected) in entries.items():
            target = stage.joinpath(*name.split("/"))
            target.parent.mkdir(parents=True, exist_ok=True)
            digest = hashlib.sha256()
            try:
                with archive.open(info) as src, open(target, "xb") as out:
                    while block := src.read(1 << 20):
                        digest.update(block)
                        out.write(block)
            except (zipfile.BadZipFile, OSError, EOFError) as err:
                raise UpdateError(tr('The runtime archive is damaged: {0}', name)) from err
            if expected is not None and digest.hexdigest() != expected:
                raise UpdateError(tr('Unexpected file contents: {0}', name))
            done += info.file_size
            if progress is not None:
                progress(done, total)
    return total


def merge_settings(old_text: bytes | None, new_text: bytes, shipped_sha: str | None = None) -> bytes:
    """cognac-settings.json: the new package's keys with the user's values kept (also keys the new one lacks).

    A file still exactly as the old release shipped it (its SHA-256 is the old SHA256SUMS.txt entry, `shipped_sha`)
    holds no choice of the user's: it becomes the new release's defaults. Any change the user made, through the
    launcher or by hand, keeps every value of theirs: also in a file saved with a byte order mark (Notepad, PowerShell
    5.1), which plain "utf-8" refuses, so that a 1440p choice used to become the package's 1080p."""
    if old_text is not None and shipped_sha and hashlib.sha256(old_text).hexdigest() == shipped_sha.lower():
        return new_text
    try:
        new = json.loads(new_text.decode("utf-8-sig"))
    except (UnicodeDecodeError, ValueError):
        new = {}
    try:
        old = json.loads(old_text.decode("utf-8-sig")) if old_text else {}
    except (UnicodeDecodeError, ValueError):
        old = {}
    merged = dict(new) if isinstance(new, dict) else {}
    if isinstance(old, dict):
        merged.update({k: v for k, v in old.items() if isinstance(k, str)})
    return (json.dumps(merged, indent=2, ensure_ascii=False) + "\n").encode("utf-8")


def list_runtime_backups(root: Path) -> list[dict]:
    found = []
    folder = root / "backup"
    if not folder.is_dir():
        return found
    for item in folder.iterdir():
        if not item.name.startswith("runtime-") or not (item / "rollback.json").is_file():
            continue
        data = common.read_json_file(str(item / "rollback.json"), None)
        if isinstance(data, dict) and data.get("format") == 1:
            found.append({"name": item.name, "from": data.get("from"), "to": data.get("to"),
                          "time": data.get("time", 0)})
    found.sort(key=lambda d: d["time"] or 0, reverse=True)
    return found


@contextlib.contextmanager
def runtime_lock(root: Path):
    """The runtime's logs\\runtime.lock, held whole (launch.ps1 takes it with FileShare.None for a game)."""
    logs = root / "logs"
    logs.mkdir(exist_ok=True)
    path = logs / "runtime.lock"
    handle = None
    if common.WINDOWS:
        import msvcrt
        try:
            handle = open(path, "a+b")
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError:
            if handle:
                handle.close()
            raise UpdateError(Msg('The runtime is in use (the game or its shader preparation runs): close it first.'))
    try:
        yield
    finally:
        if handle is not None:
            with contextlib.suppress(OSError):
                handle.seek(0)
                import msvcrt
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
            handle.close()


def _check_exe(root: Path, version: str) -> None:
    """The installed executable starts and says its version (--version prints and exits: nothing of a game runs)."""
    exe = root / "bin" / "Cognac.exe"
    if not common.WINDOWS:
        return
    try:
        done = subprocess.run([str(exe), "--version"], capture_output=True, timeout=30, cwd=str(root),
                              creationflags=common.NO_WINDOW, stdin=subprocess.DEVNULL)
    except (OSError, subprocess.TimeoutExpired) as err:
        raise UpdateError(tr('The new runtime did not start: {0}', err)) from None
    said = (done.stdout or b"").decode("utf-8", "replace") + (done.stderr or b"").decode("utf-8", "replace")
    numbers = re.findall(r"\d+(?:\.\d+){1,3}", said)
    if done.returncode != 0 or not any(compare_versions(n, version) == 0 for n in numbers):
        raise UpdateError(tr('The new runtime did not report version {0} (exit code {1}).', version,
                             done.returncode))


def install_runtime(root: Path, archive: Path, version: str, progress=None, check_exe=_check_exe,
                    caches: dict | None = None) -> dict:
    """Installs a verified runtime archive into `root` (made when missing); everything replaced or removed is kept in
    backup\\runtime-<old version>-<time>\\ with rollback.json. Puts it all back when anything fails."""
    say = progress or (lambda *a, **k: None)
    root.mkdir(parents=True, exist_ok=True)
    entries = inspect_runtime_archive(archive, version)
    unpacked = sum(info.file_size for info, _ in entries.values())
    old_version = runtime_version(root) if (root / "cognac-runtime.json").exists() else None
    old_sums = {}
    with contextlib.suppress(OSError, ValueError):
        old_sums = read_sums((root / "SHA256SUMS.txt").read_text(encoding="utf-8"))
    replaced_bytes = sum((root / n).stat().st_size for n in entries if (root / n).is_file())
    require_space(root, unpacked + replaced_bytes)
    stamp = time.strftime("%Y%m%d-%H%M%S") + "-" + secrets.token_hex(2)
    backup = root / "backup" / f"runtime-{old_version or 'none'}-{stamp}"
    record = {"format": 1, "from": old_version, "to": version, "time": time.time(), "replaced": [], "added": [],
              "removed": [], "merged": []}
    with runtime_lock(root):
        stage = Path(tempfile.mkdtemp(prefix=".ve-runtime-stage-", dir=root))
        try:
            say("unpack", 0, unpacked)
            _unpack(archive, entries, stage, lambda d, t: say("unpack", d, t))
            backup.mkdir(parents=True)
            say("install", 0, len(entries))
            try:
                for i, name in enumerate(sorted(entries, key=lambda n: (n == "bin/Cognac.exe", n))):
                    src = stage.joinpath(*name.split("/"))
                    dst = within(root, name)
                    if name in MERGED_FILES and dst.is_file():
                        merged = merge_settings(dst.read_bytes(), src.read_bytes(), old_sums.get(name))
                        if merged != dst.read_bytes():
                            keep = backup.joinpath(*name.split("/"))
                            keep.parent.mkdir(parents=True, exist_ok=True)
                            shutil.copy2(dst, keep)
                            tmp = dst.with_name(dst.name + ".ve-new")
                            tmp.write_bytes(merged)
                            os.replace(tmp, dst)
                            record["replaced"].append(name)
                        record["merged"].append(name)
                        continue
                    dst.parent.mkdir(parents=True, exist_ok=True)
                    if dst.is_file():
                        if cached_sha256(dst) == sha256_file(src):
                            continue
                        keep = backup.joinpath(*name.split("/"))
                        keep.parent.mkdir(parents=True, exist_ok=True)
                        os.replace(dst, keep)
                        record["replaced"].append(name)
                    else:
                        record["added"].append(name)
                    os.replace(src, dst)
                    say("install", i + 1, len(entries))
                # Managed files of the old package that the new one no longer has (old shader replacements): moved to
                # the backup when unchanged since their install; a file the user changed stays.
                for name, digest in old_sums.items():
                    if name in entries or name.split("/")[0] in USER_DIRS or name in USER_FILES + MERGED_FILES:
                        continue
                    path = root.joinpath(*name.split("/"))
                    if path.is_file() and not path.is_symlink() and cached_sha256(path) == digest:
                        keep = backup.joinpath(*name.split("/"))
                        keep.parent.mkdir(parents=True, exist_ok=True)
                        os.replace(path, keep)
                        record["removed"].append(name)
                (backup / "rollback.json").write_text(json.dumps(record, indent=1), encoding="utf-8")
                say("verify", 0, len(entries))
                for i, (name, (_info, expected)) in enumerate(entries.items()):
                    if name in MERGED_FILES or expected is None:
                        continue
                    if sha256_file(root.joinpath(*name.split("/"))) != expected:
                        raise UpdateError(tr('Unexpected file contents: {0}', name))
                say("start-check", None, None)
                check_exe(root, version)
                if caches and caches.get("reset_pipelines"):
                    pipelines = root / "cache" / "pipelines"
                    if pipelines.is_dir():
                        os.replace(pipelines, root / "cache" / f"pipelines-{old_version or 'old'}-{stamp}")
            except BaseException:
                _restore(root, backup, record)
                raise
        finally:
            shutil.rmtree(stage, ignore_errors=True)
    _trim_backups(root)
    _hash_cache.clear()
    return {"from": old_version, "to": version, "backup": backup.name, "replaced": len(record["replaced"]),
            "added": len(record["added"]), "removed": len(record["removed"])}


def _restore(root: Path, backup: Path, record: dict) -> None:
    """Puts a runtime back as it was before `record`'s install (files added go, files replaced or removed return)."""
    for name in record.get("added", []):
        with contextlib.suppress(OSError):
            root.joinpath(*name.split("/")).unlink()
    for name in record.get("replaced", []) + record.get("removed", []):
        keep = backup.joinpath(*name.split("/"))
        if keep.is_file():
            target = root.joinpath(*name.split("/"))
            target.parent.mkdir(parents=True, exist_ok=True)
            os.replace(keep, target)
    shutil.rmtree(backup, ignore_errors=True)
    _hash_cache.clear()


def rollback_runtime(root: Path, name: str | None = None) -> dict:
    """Returns the runtime to the version before its last update (or the backup `name`)."""
    backups = list_runtime_backups(root)
    if name:
        backups = [b for b in backups if b["name"] == name]
    if not backups:
        raise UpdateError(Msg('There is no earlier runtime version to return to.'))
    chosen = backups[0]
    folder = root / "backup" / chosen["name"]
    record = common.read_json_file(str(folder / "rollback.json"), {})
    for rel in record.get("replaced", []) + record.get("removed", []) + record.get("added", []):
        if not safe_name(rel):
            raise UpdateError(Msg('The runtime backup is not valid.'))
    with runtime_lock(root):
        # What the rollback replaces is kept too, so a rollback can itself be undone by hand.
        undo = root / "backup" / f"rolled-back-{chosen['to']}-{time.strftime('%Y%m%d-%H%M%S')}"
        for rel in record.get("replaced", []) + record.get("added", []):
            current = root.joinpath(*rel.split("/"))
            if current.is_file():
                keep = undo.joinpath(*rel.split("/"))
                keep.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(current, keep)
        _restore(root, folder, record)
    return {"from": chosen["to"], "to": chosen["from"], "version": runtime_version(root)}


def repair_runtime(root: Path, archive: Path | None = None, version: str | None = None) -> dict:
    """Files of the runtime that differ from its SHA256SUMS.txt; with the release archive of the same version, those
    files are put back from it (user files are never listed in the package)."""
    try:
        sums = read_sums((root / "SHA256SUMS.txt").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        raise UpdateError(Msg('The runtime has no checksum list: repair needs a runtime installed by the launcher '
                              'or from a release archive.')) from None
    bad = []
    for name, digest in sums.items():
        if name in MERGED_FILES:
            continue
        path = root.joinpath(*name.split("/"))
        try:
            if not path.is_file() or cached_sha256(path) != digest:
                bad.append(name)
        except OSError:
            bad.append(name)
    if not bad or archive is None:
        return {"damaged": bad, "repaired": 0}
    entries = inspect_runtime_archive(archive, version)
    with runtime_lock(root):
        with zipfile.ZipFile(archive) as z:
            for name in bad:
                if name not in entries:
                    continue
                info, expected = entries[name]
                if expected != sums[name]:
                    raise UpdateError(Msg('The release archive is another version than the installed runtime.'))
                target = within(root, name)
                target.parent.mkdir(parents=True, exist_ok=True)
                tmp = target.with_name(target.name + ".ve-repair")
                with z.open(info) as src, open(tmp, "wb") as out:
                    shutil.copyfileobj(src, out)
                if sha256_file(tmp) != expected:
                    tmp.unlink()
                    raise UpdateError(tr('Unexpected file contents: {0}', name))
                os.replace(tmp, target)
    _hash_cache.clear()
    return {"damaged": bad, "repaired": len(bad)}


def _trim_backups(root: Path) -> None:
    for old in list_runtime_backups(root)[RUNTIME_BACKUPS_KEPT:]:
        shutil.rmtree(root / "backup" / old["name"], ignore_errors=True)


# ---------------------------------------------------------------- the launcher

def _worker_module():
    return common.load_by_path("cognac_update_worker", str(HERE / "update_worker.py"))


def other_job(ctx) -> str | None:
    """The title of another job the launcher does now (a copy of saves, a backup, a mod); None when there is none. A
    launcher that is replaced ends, and such a job would end with it, half done. The quiet ones only look."""
    return next((str(job.get("title") or job["name"]) for job in ctx.jobs.list()
                 if job["state"] == "running" and job["name"] != "updates" and not job.get("quiet")), None)


def _wait_for(title: str | None) -> str:
    return tr('The update has to wait, because this is still running: {0}. Wait for it to end or cancel it.', title or "—")


def managed_download(ctx, url, dest, size, sha256, progress=None, limit=RUNTIME_LIMIT):
    if not hasattr(ctx,"transfers"):
        return download(url,dest,size,sha256,progress,limit=limit)
    spec=ctx.module("transfers").release(dict(url=url,size=size,sha256=sha256,name=url.rsplit("/",1)[-1]),limit)
    job=ctx.transfers.add(spec,1)
    ctx.transfers.wait(job,dest,progress)


def stage_launcher_update(ctx, manifest: dict, progress, guard=None) -> dict:
    """Downloads and checks the launcher archive, then starts update_worker.py and asks the launcher to end."""
    lm = manifest["launcher"]
    if desktop_build(ctx) and not lm.get("desktop"):
        raise UpdateError(tr("Waiting for a Desktop release."))
    if not portable(ctx):
        raise UpdateError(Msg('A launcher run from a source checkout is updated with Git.'))
    if compare_versions(common.VERSION, lm["min_version_for_update"]) < 0:
        raise UpdateError(tr('This launcher is too old to update itself to {0}: download the release archive.',
                             lm["version"]))
    if not getattr(ctx, "update_exit", None):
        raise UpdateError(Msg('The launcher cannot restart itself in this mode.'))
    root = app_root(ctx).resolve()
    if (root / ".cognac-update.jsonl").exists():
        raise UpdateError("Предыдущее обновление не завершено. Закройте лаунчер и выполните восстановление из docs/cognac_1.6.md.")
    asset = lm["asset"]
    require_space(Path(tempfile.gettempdir()), asset["size"] + (120 << 20))
    require_space(root, asset["size"] * 3)
    worker = Path(tempfile.mkdtemp(prefix="CognacUpdate-"))
    try:
        archive = worker / "release.zip"
        progress("download", 0, asset["size"])
        if manifest.get("desktop_source"):
            _copy_desktop(manifest, archive, progress)
        else:
            managed_download(ctx,asset["url"], archive, asset["size"], asset["sha256"],
                     lambda d, t, s, e: progress("download", d, t, s, e), limit=LAUNCHER_LIMIT)
        progress("verify", None, None)
        entries = _worker_module().inspect_release(archive, asset["sha256"], lm["version"])
        if desktop_build(ctx):
            paths = {name for _, name, _ in entries}
            if manifest.get("desktop_source"):
                if not DESKTOP_FILES <= paths:
                    raise UpdateError(tr("This package is missing the Cognac Desktop window."))
                with zipfile.ZipFile(archive) as bundle:
                    if bundle.read("Cognac/launcher/cognac/backend/desktop_publisher.json") != DESKTOP_PIN.read_bytes():
                        raise UpdateError(tr("Invalid Desktop release index."))
            if not {"launcher/desktop/CognacUI.exe", "launcher/desktop/resources/app/main.cjs"} <= paths:
                raise UpdateError(tr("This package is missing the Cognac Desktop window."))
        progress("prepare", None, None)
        shutil.copytree(root / "python", worker / "python", ignore=shutil.ignore_patterns("__pycache__"))
        shutil.copy2(HERE / "update_worker.py", worker / "update_worker.py")
        ctx.require_no_game(tr('update the launcher'))
        if other_job(ctx):                  # started while the archive was downloaded
            raise UpdateError(_wait_for(other_job(ctx)))
        if guard:
            guard()
        ctx.update_pending = True
        subprocess.Popen([str(worker / "python" / "python.exe"), "-I", str(worker / "update_worker.py"),
                          str(root), str(getattr(ctx, "desktop_pid", os.getpid())), asset["sha256"], lm["version"], "--health"],
                         cwd=str(worker), creationflags=common.NO_WINDOW, stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    except BaseException:
        ctx.update_pending = False
        shutil.rmtree(worker, ignore_errors=True)
        raise
    threading.Timer(1.5, ctx.update_exit.set).start()
    return {"restarting": True, "to": lm["version"]}


# ---------------------------------------------------------------- the jobs

STAGES = {
    "check": Msg('Checking the release'),
    "download": Msg('Downloading'),
    "verify": Msg('Checking integrity (size, SHA-256, signature)'),
    "unpack": Msg('Unpacking'),
    "install": Msg('Installing'),
    "start-check": Msg('Checking that the new version starts'),
    "prepare": Msg('Preparing the restart'),
    "rollback": Msg('Returning to the previous version'),
    "repair": Msg('Checking the installed files'),
}


def _reporter(progress, what: str):
    def report(stage, done=None, total=None, speed=None, eta=None):
        text = json.dumps({"what": what, "stage": stage, "label": str(STAGES.get(stage, stage)),
                           "speed": speed, "eta": eta}, ensure_ascii=False)
        progress(done, total, text)
    return report


def _need_manifest(ctx) -> dict:
    manifest = _state.get("manifest") or cached_manifest(ctx, load_settings(ctx)["channel"])
    if manifest is None:
        raise ApiError(Msg('Check for updates first.'), status=409)
    return manifest


def _runtime_job(ctx, manifest: dict, root: Path, consent: bool, progress, register: bool, guard=None) -> dict:
    rm = manifest.get("runtime")
    if not rm:
        raise UpdateError(Msg('This release has no runtime.'))
    if compare_versions(common.VERSION, rm["min_launcher"]) < 0:
        raise UpdateError(tr('Runtime {0} needs launcher {1} or newer: update the launcher first.', rm["version"],
                             rm["min_launcher"]))
    info = runtime_info(root, manifest)
    if info["kind"] == "foreign":
        raise UpdateError(Msg('This folder holds another runtime: Cognac never replaces it.'))
    if info["kind"] == "local" and not consent:
        raise UpdateError(Msg('The installed runtime is a local Cognac build: confirm its replacement.'))
    report = _reporter(progress, "runtime")
    asset = rm["asset"]
    folder = Path(tempfile.mkdtemp(prefix="CognacRuntime-"))
    try:
        require_space(folder, asset["size"])
        archive = folder / asset["name"]
        report("download", 0, asset["size"])
        managed_download(ctx,asset["url"], archive, asset["size"], asset["sha256"],
                 lambda d, t, s, e: report("download", d, t, s, e))
        report("verify", None, None)
        inspect_runtime_archive(archive, rm["version"])
        ctx.require_no_game(tr('update the runtime'))
        if guard:
            guard()
            if runtime_info(root, manifest)["kind"] != "official":
                raise UpdateError(Msg("The installed runtime is a local Cognac build: confirm its replacement."))
        if register and runtime_info(root, manifest)["kind"] != "missing":
            raise UpdateError(Msg("A runtime is already installed there: use Update instead."))
        result = install_runtime(root, archive, rm["version"], report, caches=manifest.get("caches"))
    finally:
        shutil.rmtree(folder, ignore_errors=True)
    ctx.update_json(SETTINGS_FILE, {}, lambda d: {**(d if isinstance(d, dict) else {}), "pending_runtime": None})
    _set_state(components=None)
    runtimes = ctx.module("runtimes")
    if runtimes is not None and hasattr(runtimes, "identify_folder_or_below"):
        records = runtimes.identify_folder_or_below(str(root))
        if records:
            runtimes.remember(ctx, records, "bundled", activate=register)
    _hash_cache.clear()
    if hasattr(ctx, "changed"):
        ctx.changed("runtimes")
    return result


def apply(ctx, body: dict, *, automatic=False) -> dict:
    """Starts an update job: what = all | launcher | runtime | install-runtime | repair | rollback."""
    if not ctx.can_run or ctx.isolated and not getattr(ctx, "update_test_mode", False):
        raise ApiError(Msg('Preview mode: nothing is installed.'), status=409)
    what = common.arg_choice(body, "what", ("all", "launcher", "runtime", "install-runtime", "repair", "rollback", "install-version"))
    consent = common.arg_bool(body, "consent", False)
    if getattr(ctx, "update_pending", False):
        raise ApiError(Msg('The launcher update has already started.'), status=409)
    ctx.require_no_game(tr('install updates'))
    if (what in ("all", "launcher") or ctx.jobs.running("install-take-former")) and other_job(ctx):
        raise ApiError(_wait_for(other_job(ctx)), status=409)
    if what == "install-version":
        manifest = version_manifest(ctx, body)
        if not manifest.get("runtime") or manifest["runtime"]["asset"]["sha256"] != body.get("sha256"):
            raise ApiError(tr("Refresh the details for the selected version."), status=409)
    else:
        manifest = None if what in ("rollback", "repair") else _need_manifest(ctx)
    if automatic:
        expected_root = active_runtime_root(ctx)
        initial = load_settings(ctx)
        verified = desktop_release() if manifest.get("desktop_source") else cached_manifest(ctx, initial["channel"])
        if not accepts(initial["channel"], manifest) or verified != manifest:
            raise ApiError(Msg("Check for updates first."), status=409)

    def still_allowed():
        prefs = load_settings(ctx)
        if (_stop.is_set() or not prefs["auto"] or not prefs["auto_install"] or
                prefs["channel"] != initial["channel"] or active_runtime_root(ctx) != expected_root or
                other_job(ctx) or status(ctx)["snoozed"]):
            raise UpdateError(tr("Automatic update deferred."))

    def work(progress):
        if not _install_lock.acquire(False):
            raise ApiError(Msg('An update is already being installed.'), status=409)
        try:
            if automatic:
                still_allowed()
                return _work(ctx, what, False, manifest, progress, guard=still_allowed)
            return _work(ctx, what, consent, manifest, progress)
        except (UpdateError, Offline) as err:
            raise ApiError(str(err) if isinstance(err, UpdateError) else
                           Msg('No internet connection: the download stopped. Nothing was changed.')) from None
        finally:
            _install_lock.release()

    job = ctx.jobs.start("updates", work, title=tr('Cognac update'))
    return {"job": job}


def _work(ctx, what: str, consent: bool, manifest: dict | None, progress, guard=None) -> dict:
    root = active_runtime_root(ctx)
    result: dict = {"what": what}
    if what == "rollback":
        if root is None:
            raise UpdateError(Msg('Choose a Cognac runtime first.'))
        _reporter(progress, "runtime")("rollback")
        ctx.require_no_game(tr('return to the previous version'))
        result["runtime"] = rollback_runtime(root)
        runtimes = ctx.module("runtimes")
        if runtimes and hasattr(runtimes, "identify_folder_or_below"):
            runtimes.remember(ctx, runtimes.identify_folder_or_below(str(root)), "bundled")
            ctx.changed("runtimes")
        # Do not immediately undo a rollback at the next automatic check.
        if load_settings(ctx)["auto_install"]:
            save_settings(ctx, {"auto_install": False})
        return result
    if what == "repair":
        if root is None:
            raise UpdateError(Msg('Choose a Cognac runtime first.'))
        report = _reporter(progress, "runtime")
        report("repair")
        found = repair_runtime(root)
        if found["damaged"]:
            manifest = _need_manifest(ctx)
            rm = manifest.get("runtime")
            version = runtime_version(root)
            if not rm or version is None or compare_versions(rm["version"], version) != 0:
                raise UpdateError(tr('{0} files differ from the package. The release of this version is not the '
                                     'latest: update the runtime instead.', len(found["damaged"])))
            folder = Path(tempfile.mkdtemp(prefix="CognacRuntime-"))
            try:
                archive = folder / rm["asset"]["name"]
                managed_download(ctx,rm["asset"]["url"], archive, rm["asset"]["size"], rm["asset"]["sha256"],
                         lambda d, t, s, e: report("download", d, t, s, e))
                ctx.require_no_game(tr('repair the runtime'))
                found = repair_runtime(root, archive, rm["version"])
            finally:
                shutil.rmtree(folder, ignore_errors=True)
        result["runtime"] = found
        return result
    if what == "install-version":
        target = app_root(ctx) / "versions" / ("City-" + manifest["runtime"]["version"])
        if target.exists() or target.resolve().parent != app_root(ctx).resolve() / "versions":
            raise UpdateError(tr("This version already has a folder. Add the folder from Installed builds."))
        result["runtime"] = _runtime_job(ctx, manifest, target, False, progress, register=True)
        return result
    if what == "install-runtime":
        target = install_target(ctx, root)
        if target is None:
            raise UpdateError(Msg('A runtime is already installed there: use Update instead.'))
        result["runtime"] = _runtime_job(ctx, manifest, target, True, progress, register=True)
        return result
    if what in ("runtime", "all") and manifest.get("runtime"):
        if root is None:
            raise UpdateError(Msg('No Cognac runtime is chosen: install one first.'))
        info = runtime_info(root, manifest)
        rm = manifest["runtime"]
        newer = info.get("version") is None or compare_versions(rm["version"], info["version"]) > 0
        if newer and compare_versions(common.VERSION, rm["min_launcher"]) >= 0:
            result["runtime"] = _runtime_job(ctx, manifest, root, consent, progress, register=False, guard=guard)
        elif newer and what == "all":
            # The runtime needs the new launcher: it is offered again by the new launcher after the restart.
            ctx.update_json(SETTINGS_FILE, {}, lambda d: {**(d if isinstance(d, dict) else {}),
                                                         "pending_runtime": rm["version"]})
        elif newer:
            raise UpdateError(tr('Runtime {0} needs launcher {1} or newer: update the launcher first.', rm["version"],
                                 rm["min_launcher"]))
    if what in ("launcher", "all") and manifest.get("launcher"):
        if compare_versions(manifest["launcher"]["version"], common.VERSION) > 0:
            result["launcher"] = stage_launcher_update(ctx, manifest, _reporter(progress, "launcher"), guard=guard)
    if len(result) == 1:
        raise UpdateError(Msg('Everything is up to date.'))
    return result


# ---------------------------------------------------------------- the thread

def automatic_target(s):
    """First installs and local or manually pinned builds stay under the user's control."""
    if (not s["settings"]["auto"] or not s["auto_install"] or not s.get("release") or
            s["checking"] or s["offline"] or s["error"] or s["busy"] or s["snoozed"] or not s["keys"]):
        return None
    launcher, runtime = s["launcher"], s["runtime"]
    previous = s.get("last_result") or {}
    failed = previous.get("ok") is False and previous.get("to") == launcher.get("latest")
    can_launcher = launcher["available"] and launcher["can_update"] and not failed
    official = runtime["available"] and runtime["kind"] == "official" and not s["pinned"]
    if can_launcher:
        return "all" if official else "launcher"
    if official and runtime["compatible"]:
        return "runtime"
    return None


def auto_apply(ctx, checked):
    target = automatic_target(checked)
    if not target or ctx.isolated or not ctx.can_run:
        return
    # While playing, wait locally. Do not ask the release server every time we retry.
    while not _stop.is_set() and not _recheck.is_set():
        now = status(ctx)
        if automatic_target(now) != target or now["snooze_key"] != checked["snooze_key"]:
            return
        try:
            if not other_job(ctx):
                apply(ctx, {"what": target}, automatic=True)
                ctx.bus.publish("updates", status(ctx))
                return
        except ApiError as exc:
            if exc.status != 409:
                raise
        if _recheck.wait(15):
            return


def _loop(ctx) -> None:
    _recheck.wait(FIRST_CHECK_DELAY)
    while not _stop.is_set():
        _recheck.clear()
        settings = load_settings(ctx)
        stamp = _desktop_stamp(ctx)
        if settings["auto"] and ctx.can_run and not ctx.isolated:
            try:
                status_now=check(ctx)
                if automatic_target(status_now):
                    auto_apply(ctx, status_now)
                elif (settings["prefetch"] and hasattr(ctx,"transfers") and not status_now.get("error")
                      and status_now["launcher"].get("source") != "desktop"):
                    manifest=cached_manifest(ctx,settings["channel"]) or {}
                    for key,cap in (("launcher",LAUNCHER_LIMIT),("runtime",RUNTIME_LIMIT)):
                        if manifest.get(key) and status_now[key].get("available"):
                            spec=ctx.module("transfers").release(manifest[key]["asset"],cap)
                            if spec["id"] not in ctx.transfers.rows: ctx.transfers.add(spec)
            except Exception:
                traceback.print_exc()
        wait = settings["interval_min"] * 60 + random.uniform(-180, 180)
        _set_state(next_check=time.time() + wait if settings["auto"] else None)
        if _stop.is_set():
            return
        # Detect a new signed local release without repeatedly contacting GitHub.
        until = time.monotonic() + max(60.0, wait)
        while not _stop.is_set() and (left := until - time.monotonic()) > 0:
            if _recheck.wait(min(30, left) if settings["auto"] else left) or _desktop_stamp(ctx) != stamp:
                break


def start(ctx) -> None:
    global _thread
    _stop.clear()
    _recheck.clear()
    if not ctx.can_run or ctx.isolated:
        return
    _thread = threading.Thread(target=_loop, args=(ctx,), name="cognac-updates", daemon=True)
    _thread.start()


def stop(ctx) -> None:
    _stop.set()
    _recheck.set()
    thread = _thread
    if thread is not None and thread.is_alive() and thread is not threading.current_thread():
        thread.join(timeout=2.0)


def routes(ctx) -> dict:
    return {
        ("GET", "/api/updates/status"): lambda _q: status(ctx),
        ("POST", "/api/updates/version"): lambda body: version_details(ctx, body),
        ("POST", "/api/updates/check"): lambda _b: check(ctx, manual=True),
        ("POST", "/api/updates/settings"): lambda body: save_settings(ctx, body),
        ("POST", "/api/updates/snooze"): lambda body: snooze(ctx, body),
        ("POST", "/api/updates/apply"): lambda body: apply(ctx, body),
        ("POST", "/api/updates/forget-result"): lambda body: forget_result(ctx, body),
    }


def state(ctx) -> dict:
    settings = load_settings(ctx)
    return {"auto": settings["auto"], "channel": settings["channel"]}
