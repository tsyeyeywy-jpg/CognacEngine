"""The launcher's updates (launcher/cognac/backend/updates.py, update_worker.py, ed25519.py), offline.

    python -m unittest discover -s tests -p "test_cognac_updates.py"

Nothing here reaches the network or a real installation: the network is a fake behind updates._OPEN, keys are made
for the run (never the release key), and every installation is a temporary folder whose path has spaces and Cyrillic
letters. Covered: version order (1.3.1.5 < 1.4.0.0), Ed25519 against RFC 8032, a signed manifest and its tampering,
the manifest's rules, downloads (size, SHA-256, retries, offline, HTTP errors), the check (ETag, rate limit and its
fallback, offline with the last verified manifest kept, unsigned and pre-releases skipped), runtime archives (paths
leaving the folder, user files, checksums, versions, a damaged archive), the runtime's installation (user files and
settings kept, obsolete files moved to the backup, a failed start check put back, the runtime lock), rollback and
repair, and the launcher release check of update_worker.py.
"""
from __future__ import annotations

import base64
import contextlib
import hashlib
import importlib.util
import io
import json
import os
import sys
import tempfile
import threading
import unittest
import urllib.error
import zipfile
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

BACK = Path(__file__).resolve().parents[1] / "launcher" / "cognac" / "backend"


def load(name, file):
    spec = importlib.util.spec_from_file_location(name, BACK / file)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


if "cognac_common" not in sys.modules:
    load("cognac_common", "common.py")
u = load("ve_updates_test", "updates.py")
worker = load("ve_update_worker_test", "update_worker.py")
ed = u.ed25519
PREFIX = u.DOWNLOAD_PREFIX


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sums(files: dict) -> bytes:
    return "".join(f"{sha(v)}  {k}\n" for k, v in sorted(files.items())).encode()


def runtime_files(version="1.4.0.0", exe=b"MZ new runtime", **extra):
    files = {
        "bin/Cognac.exe": exe,
        "bin/launch.ps1": b"# launch " + version.encode(),
        "cognac-runtime.json": b'{\n  "format": 1,\n  "runtime": "Cognac"\n}\n',
        "BUILD.txt": f"Cognac v{version} - City\n".encode(),
        "cognac-settings.json": json.dumps({"profile": "clear", "scale": "0.667", "mips": "2048",
                                              "newkey": "1"}).encode(),
        "tools/presets/settings-city-v2.ini": b"[picture]\n",
    }
    files.update(extra)
    return files


def runtime_zip(path: Path, files: dict, extra_entries=(), sums_files=None):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in files.items():
            z.writestr("runtime/" + name, data)
        z.writestr("runtime/SHA256SUMS.txt", sums(files if sums_files is None else sums_files))
        for name, data in extra_entries:
            z.writestr(name, data)
    return path


class Answer(io.BytesIO):
    def __init__(self, body: bytes, url: str, headers=None, status=200):
        super().__init__(body)
        self.url, self.status, self.headers = url, status, headers or {}


class Network:
    """updates._OPEN: url -> (status, headers, body) | an exception; the requests asked are kept."""

    def __init__(self):
        self.routes, self.asked = {}, []

    def __call__(self, request, timeout=None):
        url = request.full_url
        self.asked.append((url, dict(request.header_items())))
        found = self.routes.get(url, (404, {}, b"not found"))
        if isinstance(found, BaseException):
            raise found
        status, headers, body = found
        if status != 200:
            raise urllib.error.HTTPError(url, status, "x", headers, io.BytesIO(body))
        return Answer(body, url, headers)


class Ctx:
    """What updates.py asks of the launcher's context."""

    def __init__(self, root: Path, keys):
        self.app_root = self.repo = str(root)
        self.update_keys = keys
        self.can_run, self.isolated = True, False
        self.store, self.events, self.modules = {}, [], {}
        self.bus = SimpleNamespace(publish=lambda *a: self.events.append(a))
        self.jobs = SimpleNamespace(running=lambda name=None: False, list=lambda: [])
        self.require_no_game = lambda what: None

    def module(self, name):
        return self.modules.get(name)

    def read_json(self, name, default):
        return json.loads(json.dumps(self.store.get(name, default)))

    def write_json(self, name, data):
        self.store[name] = json.loads(json.dumps(data))

    def update_json(self, name, default, change):
        self.store[name] = change(self.read_json(name, default))
        return self.store[name]


def new_key():
    seed = os.urandom(32)
    public = ed.public_key(seed)
    return seed, {"id": u.key_id(public), "public": public.hex()}


def manifest_for(tag="v1.4.1", launcher="1.4.1", runtime="1.4.0.0", channel="stable", lzip=b"L" * 100,
                 rzip=b"R" * 200, exe=b"MZ new runtime"):
    data = {"format": 1, "product": "Cognac", "channel": channel, "tag": tag,
            "released": "2026-12-14T12:00:00Z", "notes_url": f"https://github.com/{u.REPO}/releases/tag/{tag}",
            "changes": {"en": ["Signed updates"], "ru": ["Подписанные обновления"]},
            "caches": {"pipeline_format": 3, "reset_pipelines": False, "translator": "t1"}}
    if launcher:
        name = f"Cognac-{launcher}-win64-portable.zip"
        data["launcher"] = {"version": launcher, "min_version_for_update": "1.3.0",
                            "asset": {"name": name, "url": PREFIX + f"{tag}/{name}", "size": len(lzip),
                                      "sha256": sha(lzip)}}
    if runtime:
        name = f"Cognac-runtime-{runtime}-win64.zip"
        data["runtime"] = {"version": runtime, "min_launcher": "1.4.0", "exe_sha256": sha(exe), "known_builds": {},
                           "asset": {"name": name, "url": PREFIX + f"{tag}/{name}", "size": len(rzip),
                                     "sha256": sha(rzip)}}
    return data


def publish(net: Network, seed: bytes, data: dict, prerelease=False, signature=None, releases=None):
    """Serves `data` signed with `seed` as the release `data["tag"]` (and the API's list of releases)."""
    raw = json.dumps(data).encode()
    tag = data["tag"]
    murl, surl = PREFIX + f"{tag}/{u.MANIFEST_NAME}", PREFIX + f"{tag}/{u.SIGNATURE_NAME}"
    net.routes[murl] = (200, {}, raw)
    net.routes[surl] = (200, {}, (signature if signature is not None else u.signature_line(seed, raw)).encode())
    entry = {"tag_name": tag, "prerelease": prerelease, "draft": False, "published_at": "2026-12-14T12:00:00Z",
             "assets": [{"name": u.MANIFEST_NAME, "browser_download_url": murl},
                        {"name": u.SIGNATURE_NAME, "browser_download_url": surl}]}
    listing = (releases or []) + [entry]
    net.routes[u.API_RELEASES] = (200, {"ETag": '"e1"'}, json.dumps(listing).encode())
    return raw


@contextlib.contextmanager
def network():
    net = Network()
    with mock.patch.object(u, "_OPEN", net), mock.patch.object(u.time, "sleep", lambda s: None):
        yield net


@contextlib.contextmanager
def folder(name="Тест обновлений Cognac"):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / name
        root.mkdir()
        yield root.resolve()


def tree(root: Path, skip=("backup", "logs")) -> dict:
    return {p.relative_to(root).as_posix(): p.read_bytes() for p in root.rglob("*")
            if p.is_file() and p.relative_to(root).parts[0] not in skip}


class Versions(unittest.TestCase):
    def test_numeric_order_with_four_parts(self):
        self.assertLess(u.compare_versions("1.3.1.5", "1.4.0.0"), 0)
        self.assertLess(u.compare_versions("1.3.0", "1.3.1.5"), 0)
        self.assertEqual(u.compare_versions("1.4.0", "1.4.0.0"), 0)
        self.assertEqual(u.compare_versions("v1.4.0", "1.4.0"), 0)
        self.assertGreater(u.compare_versions("1.10.0", "1.9.9.9"), 0)
        self.assertLess(u.compare_versions("1.4.0-rc.1", "1.4.0"), 0)

    def test_what_is_not_a_version(self):
        for bad in ("", "abc", "1.2.3.4.5", "1..2", None, 3):
            self.assertFalse(u.is_version(bad), bad)
            with self.assertRaises(ValueError):
                u.parse_version(bad)
        self.assertTrue(u.is_version("1.3.1.5"))


class Signatures(unittest.TestCase):
    def test_rfc8032_vector_1(self):
        seed = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
        public = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        signature = bytes.fromhex("e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555"
                                  "fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b")
        self.assertEqual(ed.public_key(seed), public)
        self.assertEqual(ed.sign(seed, b""), signature)
        self.assertTrue(ed.verify(public, b"", signature))
        self.assertFalse(ed.verify(public, b"x", signature))
        self.assertFalse(ed.verify(public, b"", signature[:-1] + bytes([signature[-1] ^ 1])))

    def test_a_signed_manifest_and_its_tampering(self):
        seed, key = new_key()
        keys = u.trusted_keys(SimpleNamespace(update_keys=[key]))
        raw = json.dumps(manifest_for()).encode()
        line = u.signature_line(seed, raw)
        self.assertEqual(u.read_manifest(raw, line, keys)["launcher"]["version"], "1.4.1")
        with self.assertRaises(u.UpdateError):
            u.read_manifest(raw.replace(b"1.4.1", b"1.4.2"), line, keys)
        other, _ = new_key()
        with self.assertRaises(u.UpdateError):
            u.read_manifest(raw, u.signature_line(other, raw), keys)
        with self.assertRaises(u.UpdateError):
            u.read_manifest(raw, "ed25519 0000 AAAA", keys)
        with self.assertRaises(u.UpdateError):
            u.read_manifest(raw, line, [])

    def test_the_shipped_key_file_holds_no_private_key(self):
        data = json.loads((BACK / "update_keys.json").read_text(encoding="utf-8"))
        self.assertEqual(data["format"], 1)
        for key in data["keys"]:
            self.assertEqual(set(key) - {"id", "public", "note", "added"}, set())
            self.assertEqual(len(bytes.fromhex(key["public"])), 32)


class Manifest(unittest.TestCase):
    def test_rules_of_assets(self):
        good = manifest_for()
        self.assertEqual(u.validate_manifest(good)["runtime"]["version"], "1.4.0.0")
        name = "Cognac-1.4.1-win64-portable.zip"
        for change in ({"name": "other.zip"}, {"url": "http://github.com/x/" + name},
                       {"url": f"https://github.com/someone/else/releases/download/v1/{name}"},
                       {"url": PREFIX + f"v1.4.1/../{name}"}, {"size": 0}, {"size": True},
                       {"size": u.LAUNCHER_LIMIT + 1}, {"sha256": "z" * 64}):
            data = json.loads(json.dumps(good))
            data["launcher"]["asset"].update(change)
            with self.subTest(change=change), self.assertRaises(u.UpdateError):
                u.validate_manifest(data)

    def test_rules_of_the_whole(self):
        for change in ({"format": 2}, {"product": "Other"}, {"channel": "unknown"}, {"tag": "v 1"},
                       {"launcher": None, "runtime": None}):
            data = dict(manifest_for(), **change)
            with self.subTest(change=change), self.assertRaises(u.UpdateError):
                u.validate_manifest(data)
        data = manifest_for()
        data["notes_url"] = "https://evil.invalid/notes"
        self.assertIsNone(u.validate_manifest(data)["notes_url"])


class Download(unittest.TestCase):
    URL = PREFIX + "v1.4.1/Cognac-1.4.1-win64-portable.zip"

    def test_a_good_download_reports_progress(self):
        body = os.urandom(700_000)
        seen = []
        with network() as net, folder() as root:
            net.routes[self.URL] = (200, {}, body)
            u.download(self.URL, root / "a.zip", len(body), sha(body), lambda *a: seen.append(a))
            self.assertEqual((root / "a.zip").read_bytes(), body)
        self.assertEqual(seen[-1][:2], (len(body), len(body)))
        self.assertTrue(all(s[2] > 0 for s in seen))

    def test_what_is_not_the_file(self):
        body = b"x" * 1000
        with network() as net, folder() as root:
            net.routes[self.URL] = (200, {}, body)
            with self.assertRaises(u.UpdateError):
                u.download(self.URL, root / "a.zip", len(body), sha(b"other"))
            with self.assertRaises(u.UpdateError):        # more than announced
                u.download(self.URL, root / "a.zip", len(body) - 1, sha(body))
            with self.assertRaises(u.UpdateError):
                u.download("https://example.invalid/a.zip", root / "a.zip", 1, sha(body))
            with self.assertRaises(u.UpdateError):
                u.download(self.URL, root / "a.zip", u.RUNTIME_LIMIT + 1, sha(body))
            net.routes[self.URL] = (404, {}, b"")
            with self.assertRaises(u.UpdateError):
                u.download(self.URL, root / "a.zip", len(body), sha(body))

    def test_offline_is_tried_again_then_said(self):
        with network() as net, folder() as root:
            net.routes[self.URL] = urllib.error.URLError("no route")
            with self.assertRaises(u.Offline):
                u.download(self.URL, root / "a.zip", 10, sha(b"0123456789"))
            self.assertEqual(len(net.asked), u.ATTEMPTS)


class Check(unittest.TestCase):
    def setUp(self):
        self.seed, key = new_key()
        self.keys = [key]
        u._state.clear()
        # The releases published here are newer than this launcher, whatever version the repository is at.
        version = mock.patch.object(u.common, "VERSION", "1.4.0")
        version.start()
        self.addCleanup(version.stop)

    def test_desktop_only_accepts_desktop_releases(self):
        with network() as net, folder() as root:
            ctx = Ctx(root, self.keys)
            for path in ("python/python.exe", "launcher/desktop/CognacUI.exe"):
                (root / path).parent.mkdir(parents=True)
                (root / path).touch()
            data = manifest_for()
            publish(net, self.seed, data)
            s = u.check(ctx, manual=True)
            self.assertFalse(s["launcher"]["can_update"])
            self.assertIsNone(u.automatic_target(s))
            data["launcher"]["desktop"] = True
            publish(net, self.seed, data)
            s = u.check(ctx, manual=True)
            self.assertTrue(s["launcher"]["can_update"])
            self.assertEqual(u.automatic_target(s), "launcher")
            self.assertEqual(u.version_details(ctx, {"tag":data["tag"]})["version"], "1.4.0.0")
            with self.assertRaises(u.ApiError):
                u.version_details(ctx, {"tag":"v9.9.9"})

    def test_automatic_updates_respect_the_selection_and_preferences(self):
        with network() as net, folder() as root:
            ctx = Ctx(root, self.keys)
            publish(net, self.seed, manifest_for())
            s = u.check(ctx, manual=True)
            self.assertTrue(s["auto_install"])
            rt = s["runtime"]
            self.assertIsNone(u.automatic_target(s))
            rt.update(kind="official", available=True, compatible=True)
            self.assertEqual(u.automatic_target(s), "runtime")
            for key in ("snoozed", "pinned", "offline", "busy", "checking", "error"):
                self.assertIsNone(u.automatic_target(dict(s, **{key:True})), key)
            for kind in ("missing", "foreign", "local"):
                self.assertIsNone(u.automatic_target(dict(s, runtime=dict(rt, kind=kind))))
            self.assertIsNone(u.automatic_target(dict(s, runtime=dict(rt, compatible=False))))
            s["launcher"]["can_update"] = True
            self.assertEqual(u.automatic_target(s), "all")
            u.save_settings(ctx, {"auto_install":False})
            self.assertFalse(u.status(ctx)["auto_install"])
            self.assertIsNone(u.automatic_target(dict(s, auto_install=False)))

    def test_a_signed_release_is_offered_and_the_etag_is_used(self):
        with network() as net, folder() as root:
            ctx = Ctx(root, self.keys)
            publish(net, self.seed, manifest_for())
            s = u.check(ctx, manual=True)
            self.assertIsNone(s["error"])
            self.assertTrue(s["launcher"]["available"])
            self.assertEqual(s["launcher"]["latest"], "1.4.1")
            self.assertEqual(s["runtime"]["kind"], "missing")
            self.assertEqual(s["release"]["changes"]["ru"], ["Подписанные обновления"])
            self.assertTrue(ctx.events)
            net.routes[u.API_RELEASES] = (304, {}, b"")
            net.asked.clear()
            s = u.check(ctx, manual=True)
            self.assertIsNone(s["error"])
            api = [h for url, h in net.asked if url == u.API_RELEASES]
            self.assertEqual(api[0].get("If-none-match"), '"e1"')

    def test_unsigned_badly_signed_and_pre_releases_are_not_offered(self):
        with network() as net, folder() as root:
            ctx = Ctx(root, self.keys)
            other, _ = new_key()
            publish(net, other, manifest_for())
            s = u.check(ctx, manual=True)
            self.assertFalse(s["launcher"]["available"])
            self.assertIn("signature", s["error"])
            u._state.clear()
            net.routes[u.API_RELEASES] = (200, {}, json.dumps([{"tag_name": "v1.3.0", "assets": [
                {"name": "Cognac-1.3.0-win64-portable.zip", "browser_download_url": PREFIX + "v1.3.0/x"}]}]
            ).encode())
            ctx = Ctx(root, self.keys)
            s = u.check(ctx, manual=True)
            self.assertFalse(s["launcher"]["available"])
            self.assertIsNotNone(s["error"])
            u._state.clear()
            ctx = Ctx(root, self.keys)
            publish(net, self.seed, manifest_for(tag="v1.5.0-rc.1", launcher="1.5.0"), prerelease=True)
            self.assertFalse(u.check(ctx, manual=True)["launcher"]["available"])
            ctx.store[u.SETTINGS_FILE] = {"channel": "experimental"}
            self.assertEqual(u.check(ctx, manual=True)["launcher"]["latest"], "1.5.0")

    def test_offline_keeps_the_last_verified_release(self):
        with network() as net, folder() as root:
            ctx = Ctx(root, self.keys)
            publish(net, self.seed, manifest_for())
            u.check(ctx, manual=True)
            u._state.clear()
            net.routes.clear()
            net.routes[u.API_RELEASES] = urllib.error.URLError("offline")
            s = u.check(ctx, manual=True)
            self.assertTrue(s["offline"])
            self.assertEqual(s["launcher"]["latest"], "1.4.1")
            # A cache file is never trusted by itself: another key's signature in it is refused.
            cache = ctx.store[u.CACHE_FILE]
            cache["manifest_sig"] = u.signature_line(new_key()[0], base64.b64decode(cache["manifest_raw"]))
            u._state.clear()
            self.assertIsNone(u.cached_manifest(ctx, "stable"))

    def test_the_rate_limit_falls_back_to_the_latest_release_address(self):
        with network() as net, folder() as root:
            ctx = Ctx(root, self.keys)
            raw = json.dumps(manifest_for()).encode()
            net.routes[u.API_RELEASES] = (403, {"X-RateLimit-Remaining": "0", "X-RateLimit-Reset": "9999999999"},
                                          b"{}")
            net.routes[u.LATEST_DOWNLOAD + u.MANIFEST_NAME] = (200, {}, raw)
            net.routes[u.LATEST_DOWNLOAD + u.SIGNATURE_NAME] = (200, {}, u.signature_line(self.seed, raw).encode())
            s = u.check(ctx, manual=True)
            self.assertIsNone(s["error"])
            self.assertEqual(s["launcher"]["latest"], "1.4.1")
            self.assertGreater(s["rate_limited_until"], 0)
            net.asked.clear()
            u.check(ctx, manual=True)       # within the limit's window the API is not asked
            self.assertNotIn(u.API_RELEASES, [url for url, _ in net.asked])

    def test_preview_never_asks_the_network(self):
        with network() as net, folder() as root:
            ctx = Ctx(root, self.keys)
            ctx.can_run, ctx.isolated = False, True
            publish(net, self.seed, manifest_for())
            s = u.check(ctx, manual=True)
            self.assertEqual(net.asked, [])
            self.assertFalse(s["launcher"]["available"])

    def test_settings_and_snooze(self):
        with folder() as root:
            ctx = Ctx(root, self.keys)
            ctx.jobs = SimpleNamespace(running=lambda name=None: False)
            s = u.save_settings(ctx, {"auto": False, "channel": "experimental", "interval_min": 30})
            self.assertEqual(s["settings"], {"auto": False, "prefetch": False, "channel": "experimental", "interval_min": 30})
            with self.assertRaises(u.ApiError):
                u.save_settings(ctx, {"interval_min": 5})
            u.snooze(ctx, {"key": "1.4.1+None", "hours": 24})
            self.assertIn("1.4.1+None", u.load_settings(ctx)["snoozed"])


class TheLauncherEndsForItsUpdate(unittest.TestCase):
    """A launcher that replaces itself ends, and what it is doing ends with it: a copy of the saves, a backup, a mod."""

    def context(self, root, *jobs):
        ctx = Ctx(root, [])
        ctx.update_test_mode, ctx.update_exit = True, threading.Event()
        ctx.started = []
        ctx.jobs = SimpleNamespace(running=lambda name=None: False, list=lambda: list(jobs),
                                   start=lambda name, work, **kw: ctx.started.append(name) or "job-1")
        return ctx

    def test_no_launcher_update_while_another_job_runs(self):
        copying = {"name": "install-migrate-data", "title": "Copying the data folder", "state": "running", "quiet": False}
        done, probe = dict(copying, state="done"), dict(copying, name="hardware-probe", quiet=True)
        with folder() as root, mock.patch.dict(u._state, {"manifest": manifest_for()}):
            for what, jobs, starts in (("all", [copying], False), ("launcher", [copying], False),
                                       ("runtime", [copying], True), ("all", [done, probe], True)):
                ctx = self.context(root, *jobs)
                if starts:
                    self.assertEqual(u.apply(ctx, {"what": what, "consent": True}), {"job": "job-1"}, what)
                    continue
                with self.assertRaises(u.ApiError) as caught:
                    u.apply(ctx, {"what": what, "consent": True})
                self.assertEqual((caught.exception.status, ctx.started), (409, []))
                self.assertIn("Copying the data folder", caught.exception.message)

    def test_nor_when_one_was_started_during_the_download(self):
        with folder() as base:
            root = base / "Cognac"
            (root / "python").mkdir(parents=True)
            (root / "python" / "python.exe").write_bytes(b"python")
            archive = launcher_zip(base / "Cognac-1.9.0-win64-portable.zip", "1.9.0")
            data = archive.read_bytes()
            manifest = {"launcher": {"version": "1.9.0", "min_version_for_update": "1.3.0", "asset": {
                "name": archive.name, "url": "x", "size": len(data), "sha256": sha(data)}}}
            running = []
            ctx = self.context(root)
            ctx.jobs.list = lambda: running

            def download(url, path, *a, **k):
                path.write_bytes(data)
                running.append({"name": "library-backup", "title": "A copy of the saves", "state": "running", "quiet": False})

            with mock.patch.object(u, "download", download), mock.patch.object(u, "portable", lambda ctx: True), \
                    mock.patch.object(u.subprocess, "Popen") as popen, self.assertRaises(u.UpdateError) as caught:
                u.stage_launcher_update(ctx, manifest, lambda *a: None)
            self.assertIn("A copy of the saves", str(caught.exception))
            popen.assert_not_called()
            self.assertFalse(ctx.update_pending)
            self.assertFalse(ctx.update_exit.is_set())


class RuntimeArchive(unittest.TestCase):
    def test_a_good_archive_and_the_version_from_build_txt(self):
        with folder() as root:
            path = runtime_zip(root / "r.zip", runtime_files())
            entries = u.inspect_runtime_archive(path, "1.4.0.0")
            self.assertIn("bin/Cognac.exe", entries)
            with self.assertRaises(u.UpdateError):
                u.inspect_runtime_archive(path, "1.4.0.1")

    def test_bad_archives(self):
        files = runtime_files()
        cases = {
            "zip-slip": dict(extra_entries=[("runtime/../evil.txt", b"x")]),
            "drive": dict(extra_entries=[("runtime/C:/evil.txt", b"x")]),
            "outside": dict(extra_entries=[("other/evil.txt", b"x")]),
            "user file": dict(files=dict(files, **{"user.env": b"LARP_X=1"})),
            "user folder": dict(files=dict(files, **{"data/7952987A/save.bin": b"save"})),
            "unlisted": dict(sums_files={k: v for k, v in files.items() if k != "BUILD.txt"}),
            "missing exe": dict(files={k: v for k, v in files.items() if k != "bin/Cognac.exe"}),
            "foreign": dict(files=dict(files, **{"cognac-runtime.json": b'{"format":1,"runtime":"Other"}'})),
        }
        with folder() as root:
            for name, case in cases.items():
                path = runtime_zip(root / f"{len(name)}.zip", case.get("files", files), case.get("extra_entries", ()),
                                   case.get("sums_files"))
                with self.subTest(case=name), self.assertRaises(u.UpdateError):
                    u.inspect_runtime_archive(path, "1.4.0.0")
            good = runtime_zip(root / "good.zip", files)
            broken = root / "broken.zip"
            broken.write_bytes(good.read_bytes()[: good.stat().st_size // 2])
            with self.assertRaises(u.UpdateError):
                u.inspect_runtime_archive(broken, "1.4.0.0")


def old_runtime(root: Path) -> dict:
    """An older runtime under today's names, installed by a release (with its SHA256SUMS.txt) and used: user files,
    saves, caches. The published 1.3.1.5 has the former names, which no update replaces: test_cognac_from_130.py."""
    managed = {
        "bin/Cognac.exe": b"MZ old runtime",
        "bin/launch.ps1": b"# launch 1.3.1.5",
        "cognac-runtime.json": b'{\n  "format": 1,\n  "runtime": "Cognac"\n}\n',
        "BUILD.txt": b"Cognac v1.3.1.5 - City\n",
        "tools/presets/settings-city-v2.ini": b"[old]\n",
        "bin/shader-replace/obsolete.dxil": b"old shader",
        "bin/shader-replace/changed-by-user.dxil": b"old shader 2",
        "cognac-settings.json": b'{"profile": "city", "scale": "0.45"}',
    }
    for name, data in managed.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_bytes(data)
    (root / "SHA256SUMS.txt").write_bytes(sums(managed))
    user = {
        "user.env": b"LARP_HITCH_MS=250\n", "user.ps1": b"# mine\n", "game-dir.txt": "D:\\Игры\\Game\n".encode(),
        "options.ini": b"frame_rate = 60\n", "data/7952987A/save.bin": b"SAVE", "cache/pipelines/a.bin": b"PSO",
        "mods/my-mod/init.lua": b"-- mod", "logs/play.log": b"log",
    }
    for name, data in user.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_bytes(data)
    (root / "cognac-settings.json").write_text(json.dumps({"profile": "city", "scale": "0.45", "custom": "x"}),
                                                 encoding="utf-8")
    (root / "bin/shader-replace/changed-by-user.dxil").write_bytes(b"edited by the user")
    return user


class RuntimeInstall(unittest.TestCase):
    def test_install_keeps_user_files_then_rolls_back(self):
        with folder("Мой рантайм Cognac") as base:
            root = base / "Cognac runtime"
            root.mkdir()
            user = old_runtime(root)
            archive = runtime_zip(base / "Cognac-runtime-1.4.0.0-win64.zip", runtime_files())
            checked = []
            result = u.install_runtime(root, archive, "1.4.0.0", check_exe=lambda r, v: checked.append(v))
            self.assertEqual(checked, ["1.4.0.0"])
            self.assertEqual((result["from"], result["to"]), ("1.3.1.5", "1.4.0.0"))
            self.assertEqual(u.runtime_version(root), "1.4.0.0")
            self.assertEqual((root / "bin/Cognac.exe").read_bytes(), b"MZ new runtime")
            for name, data in user.items():
                self.assertEqual((root / name).read_bytes(), data, name)
            settings = json.loads((root / "cognac-settings.json").read_text(encoding="utf-8"))
            self.assertEqual(settings["scale"], "0.45")          # the user's value, not the new default
            self.assertEqual(settings["custom"], "x")
            self.assertEqual(settings["newkey"], "1")            # a setting the new version added
            self.assertFalse((root / "bin/shader-replace/obsolete.dxil").exists())
            self.assertEqual((root / "bin/shader-replace/changed-by-user.dxil").read_bytes(), b"edited by the user")
            backups = u.list_runtime_backups(root)
            self.assertEqual(backups[0]["from"], "1.3.1.5")
            self.assertTrue((root / "backup" / backups[0]["name"] / "bin/shader-replace/obsolete.dxil").is_file())
            self.assertEqual(u.runtime_info(root)["rollback"]["name"], backups[0]["name"])

            back = u.rollback_runtime(root)
            self.assertEqual(back["version"], "1.3.1.5")
            self.assertEqual((root / "bin/Cognac.exe").read_bytes(), b"MZ old runtime")
            self.assertEqual((root / "bin/shader-replace/obsolete.dxil").read_bytes(), b"old shader")
            self.assertFalse((root / "tools/presets/settings-city-v2.ini").read_bytes() == b"[picture]\n")
            for name, data in user.items():
                self.assertEqual((root / name).read_bytes(), data, name)
            self.assertEqual(json.loads((root / "cognac-settings.json").read_text(encoding="utf-8"))["scale"], "0.45")

    def test_a_file_unlike_its_checksum_changes_nothing(self):
        # The names are checked when the archive is inspected, the contents while it is unpacked into the stage
        # folder: either way before any installed file is replaced.
        with folder() as base:
            root = base / "rt"
            root.mkdir()
            old_runtime(root)
            before = tree(root)
            files = runtime_files()
            archive = runtime_zip(base / "r.zip", files, sums_files=dict(files, **{"bin/launch.ps1": b"other"}))
            with self.assertRaises(u.UpdateError):
                u.install_runtime(root, archive, "1.4.0.0", check_exe=lambda r, v: None)
            self.assertEqual(tree(root), before)
            self.assertFalse([p for p in root.iterdir() if p.name.startswith(".ve-runtime-stage-")])

    def test_a_failed_start_check_puts_everything_back(self):
        with folder() as base:
            root = base / "rt"
            root.mkdir()
            old_runtime(root)
            before = tree(root)
            archive = runtime_zip(base / "r.zip", runtime_files())

            def refuse(_root, version):
                raise u.UpdateError("did not start")
            with self.assertRaises(u.UpdateError):
                u.install_runtime(root, archive, "1.4.0.0", check_exe=refuse)
            self.assertEqual(tree(root), before)
            self.assertEqual(u.list_runtime_backups(root), [])

    def test_the_pipeline_cache_is_set_aside_when_the_release_says(self):
        with folder() as base:
            root = base / "rt"
            root.mkdir()
            old_runtime(root)
            archive = runtime_zip(base / "r.zip", runtime_files())
            u.install_runtime(root, archive, "1.4.0.0", check_exe=lambda r, v: None, caches={"reset_pipelines": True})
            self.assertFalse((root / "cache/pipelines").exists())
            kept = [p for p in (root / "cache").iterdir() if p.name.startswith("pipelines-1.3.1.5-")]
            self.assertEqual(len(kept), 1)
            self.assertEqual((kept[0] / "a.bin").read_bytes(), b"PSO")

    @unittest.skipUnless(sys.platform == "win32", "the lock is Windows' byte-range lock")
    def test_a_running_game_holds_the_runtime(self):
        import msvcrt
        with folder() as base:
            root = base / "rt"
            root.mkdir()
            old_runtime(root)
            archive = runtime_zip(base / "r.zip", runtime_files())
            with open(root / "logs" / "runtime.lock", "a+b") as held:
                msvcrt.locking(held.fileno(), msvcrt.LK_NBLCK, 1)
                try:
                    with self.assertRaises(u.UpdateError):
                        u.install_runtime(root, archive, "1.4.0.0", check_exe=lambda r, v: None)
                finally:
                    held.seek(0)
                    msvcrt.locking(held.fileno(), msvcrt.LK_UNLCK, 1)
            self.assertEqual((root / "bin/Cognac.exe").read_bytes(), b"MZ old runtime")

    def test_a_fresh_install_and_repair(self):
        with folder() as base:
            root = base / "новый рантайм"
            files = runtime_files()
            archive = runtime_zip(base / "r.zip", files)
            u.install_runtime(root, archive, "1.4.0.0", check_exe=lambda r, v: None)
            self.assertEqual(u.runtime_info(root)["kind"], "local")
            self.assertEqual(u.repair_runtime(root)["damaged"], [])
            (root / "bin/launch.ps1").write_bytes(b"damaged")
            self.assertEqual(u.repair_runtime(root)["damaged"], ["bin/launch.ps1"])
            fixed = u.repair_runtime(root, archive, "1.4.0.0")
            self.assertEqual(fixed["repaired"], 1)
            self.assertEqual((root / "bin/launch.ps1").read_bytes(), files["bin/launch.ps1"])

    def test_official_local_and_foreign_runtimes(self):
        with folder() as base:
            official = base / "official"
            (official / "bin").mkdir(parents=True)
            (official / "cognac-runtime.json").write_text('{"format": 1, "runtime": "Cognac"}')
            (official / "bin/Cognac.exe").write_bytes(b"MZ new runtime")
            data = u.validate_manifest(manifest_for())
            self.assertEqual(u.runtime_info(official, data)["kind"], "official")
            self.assertEqual(u.runtime_info(official)["kind"], "local")
            foreign = base / "foreign"
            foreign.mkdir()
            (foreign / "cognac-runtime.json").write_text('{"format": 1, "runtime": "VIctory"}')
            self.assertEqual(u.runtime_info(foreign)["kind"], "foreign")
            # Cognac Next is a Cognac package, but of its own line: the stable release must never land on it.
            (official / "cognac-features.json").write_bytes(
                b'\xef\xbb\xbf{"format": 1, "features": ["frame-warp"], "label": "Cognac Next", "experimental": true}')
            info = u.runtime_info(official)
            self.assertEqual((info["kind"], info["line"]), ("foreign", "Cognac Next"))
            for text in (b'{"format": 1, "features": [], "label": "Cognac"}', b'{"format": 1, "features": []}', b"{broken", b"[]"):
                (official / "cognac-features.json").write_bytes(text)
                self.assertNotEqual(u.runtime_info(official)["kind"], "foreign", text)
            self.assertEqual(u.runtime_info(base / "absent")["kind"], "missing")

    def test_merge_settings(self):
        merged = json.loads(u.merge_settings(b'{"scale": "0.45", "mine": 1}', b'{"scale": "0.667", "new": "y"}'))
        self.assertEqual(merged, {"scale": "0.45", "new": "y", "mine": 1})
        self.assertEqual(json.loads(u.merge_settings(b"not json", b'{"a": 1}')), {"a": 1})
        shipped = b'{"profile": "city", "scale": "0.45"}'
        self.assertEqual(u.merge_settings(shipped, b'{"profile": "clear"}', sha(shipped)), b'{"profile": "clear"}')
        self.assertEqual(json.loads(u.merge_settings(shipped, b'{"profile": "clear"}', sha(b"other"))),
                         {"profile": "city", "scale": "0.45"})

    def test_settings_saved_with_a_byte_order_mark_keep_the_users_values(self):
        bom = b"\xef\xbb\xbf"
        merged = json.loads(u.merge_settings(bom + b'{"out": "2560x1440"}', bom + b'{"out": "1920x1080", "new": 1}'))
        self.assertEqual(merged, {"out": "2560x1440", "new": 1})
        self.assertFalse(u.merge_settings(bom + b'{"a": 1}', b'{"b": 2}').startswith(bom))       # written without one
        shipped = bom + b'{"profile": "city"}'
        self.assertEqual(u.merge_settings(shipped, b'{"profile": "clear"}', sha(shipped)), b'{"profile": "clear"}')

    def test_untouched_settings_take_the_new_defaults(self):
        with folder() as base:
            root = base / "rt"
            root.mkdir()
            old_runtime(root)
            shipped = b'{"profile": "city", "scale": "0.45"}'
            (root / "cognac-settings.json").write_bytes(shipped)       # as old_runtime's SHA256SUMS.txt lists it
            archive = runtime_zip(base / "r.zip", runtime_files())
            u.install_runtime(root, archive, "1.4.0.0", check_exe=lambda r, v: None)
            self.assertEqual(json.loads((root / "cognac-settings.json").read_text(encoding="utf-8"))["scale"], "0.667")
            u.rollback_runtime(root)
            self.assertEqual((root / "cognac-settings.json").read_bytes(), shipped)


class InstallTheRuntime(unittest.TestCase):
    """"Install the runtime" from the button to the files: every place the page offers it for is one the job takes."""

    MANIFEST = {"tag": "v1.5.0", "channel": "stable", "released": "2026-12-16T00:00:00Z", "changes": {}, "notes_url": None,
                "caches": None, "launcher": None}

    def context(self, base: Path, chosen: Path | None = None):
        app = base / "Cognac"
        app.mkdir()
        ctx = Ctx(app, [])
        record = {"adapter": "cognac-package", "path": str(chosen)} if chosen else None
        ctx.modules["runtimes"] = SimpleNamespace(active=lambda c: record, identify_folder_or_below=lambda path: [])
        archive = runtime_zip(base / "r.zip", runtime_files("1.5.0.0"))
        manifest = dict(self.MANIFEST, runtime={
            "version": "1.5.0.0", "min_launcher": "1.4.0", "known_builds": {}, "exe_sha256": sha(b"MZ new runtime"),
            "asset": {"name": "r.zip", "size": archive.stat().st_size, "sha256": "0" * 64, "url": "x"}})
        return app, ctx, manifest, archive

    def work(self, ctx, manifest, archive, what="install-runtime"):
        real = u.install_runtime
        with mock.patch.object(u, "download", lambda url, path, *a, **k: path.write_bytes(archive.read_bytes())), \
                mock.patch.object(u, "install_runtime", lambda *a, **k: real(*a, check_exe=lambda r, v: None, **k)):
            return u._work(ctx, what, True, manifest, lambda *a: None)

    def shown(self, ctx, manifest):
        with mock.patch.dict(u._state, {"manifest": manifest}):
            return u.status(ctx)["runtime"]

    def test_versioned_city_label_is_stable_but_next_is_foreign(self):
        with folder() as root:
            (root/"cognac-runtime.json").write_text(json.dumps({"runtime":"Cognac","version":"1.4.0.3"}))
            label=root/"cognac-features.json"
            label.write_text(json.dumps({"label":"Cognac City 1.4.0.3"}))
            self.assertIsNone(u.runtime_line(root))
            self.assertEqual(u.runtime_info(root)["kind"],"local")
            for foreign in ("Cognac Next", "Cognac City 1.4.0.3 test", "Cognac City 1.4.0.4"):
                label.write_text(json.dumps({"label":foreign}))
                self.assertEqual(u.runtime_info(root)["kind"],"foreign")

    def test_into_the_launcher_only_archive(self):
        # tools/build_release.py puts runtime\\README.txt into the archive without a runtime: an empty place.
        with folder() as base:
            app, ctx, manifest, archive = self.context(base)
            (app / "runtime").mkdir()
            (app / "runtime" / "README.txt").write_text("A runtime may be put here.", encoding="utf-8")
            shown = self.shown(ctx, manifest)
            self.assertEqual((shown["kind"], shown["can_install"], shown["install_target"]),
                             ("missing", True, str(app / "runtime")))
            self.work(ctx, manifest, archive)
            self.assertEqual(u.runtime_info(app / "runtime", manifest)["kind"], "official")
            # Installed now: the page offers it no more, and the job refuses a second one.
            ctx.modules["runtimes"].active = lambda c: {"adapter": "cognac-package", "path": str(app / "runtime")}
            self.assertFalse(self.shown(ctx, manifest)["can_install"])
            with self.assertRaises(u.UpdateError):
                self.work(ctx, manifest, archive)

    def test_where_no_folder_is_and_where_the_chosen_one_was_deleted(self):
        with folder() as base:
            app, ctx, manifest, archive = self.context(base)
            self.assertEqual(self.shown(ctx, manifest)["install_target"], str(app / "runtime"))
            self.work(ctx, manifest, archive)
            self.assertTrue((app / "runtime" / "bin" / "Cognac.exe").is_file())
        with folder() as base:
            app, ctx, manifest, archive = self.context(base, chosen=base / "my own")
            self.assertEqual(self.shown(ctx, manifest)["install_target"], str(base / "my own"))
            self.work(ctx, manifest, archive)
            self.assertTrue((base / "my own" / "bin" / "Cognac.exe").is_file())

    def test_beside_another_runtime_which_is_never_replaced(self):
        with folder() as base:
            app, ctx, manifest, archive = self.context(base, chosen=base / "Cognac" / "runtime")
            other = {"victoria-runtime.json": b'{"format": 1, "runtime": "VictoriaEngine"}', "data/save.bin": b"a save"}
            for name, data in other.items():
                (app / "runtime" / name).parent.mkdir(parents=True, exist_ok=True)
                (app / "runtime" / name).write_bytes(data)
            shown = self.shown(ctx, manifest)
            self.assertEqual((shown["kind"], shown["can_install"], shown["install_target"]),
                             ("foreign", True, str(app / "runtime-cognac")))
            self.work(ctx, manifest, archive)
            self.assertTrue((app / "runtime-cognac" / "bin" / "Cognac.exe").is_file())
            self.assertEqual({p.relative_to(app / "runtime").as_posix(): p.read_bytes()
                              for p in (app / "runtime").rglob("*") if p.is_file()}, other)

    def test_an_update_of_a_runtime_that_is_current_says_so(self):
        with folder() as base:
            app, ctx, manifest, archive = self.context(base, chosen=base / "Cognac" / "runtime")
            self.work(ctx, manifest, archive)
            with self.assertRaises(u.UpdateError) as caught:
                self.work(ctx, manifest, archive, what="runtime")
            self.assertEqual(str(caught.exception), "Everything is up to date.")


def launcher_zip(path: Path, version="1.4.1", extra=None, unlisted=None):
    files = {"CognacLauncher.exe": b"window", "python/python.exe": b"python",
             "launcher/cognac/server.py": b"server", "launcher/cognac/pipe.py": b"pipe",
             "launcher/cognac/backend/common.py": f'MODULES = ()\nVERSION = "{version}"\n'.encode(),
             "launcher/cognac/backend/update_worker.py": b"worker"}
    files.update(extra or {})
    with zipfile.ZipFile(path, "w") as z:
        for name, data in {**files, **(unlisted or {})}.items():
            z.writestr("Cognac/" + name, data)
        z.writestr("Cognac/SHA256SUMS.txt", sums(files))
    return path


class LauncherRelease(unittest.TestCase):
    def test_the_worker_checks_the_launcher_release(self):
        with folder() as base:
            good = launcher_zip(base / "Cognac-1.4.1-win64-portable.zip")
            chosen = worker.inspect_release(good, sha(good.read_bytes()), "1.4.1")
            self.assertIn("launcher/cognac/backend/update_worker.py", [name for _, name, _ in chosen])
            with self.assertRaises(ValueError):
                worker.inspect_release(good, sha(b"other"), "1.4.1")
            with self.assertRaises(ValueError):
                worker.inspect_release(good, sha(good.read_bytes()), "1.4.2")
            bad = launcher_zip(base / "bad.zip", unlisted={"launcher/cognac/extra.py": b"x"})
            with self.assertRaises(ValueError):
                worker.inspect_release(bad, sha(bad.read_bytes()), "1.4.1")
            # Runtime, user and cache files in a launcher archive are never installed by the launcher update.
            mixed = launcher_zip(base / "mixed.zip", unlisted={"runtime/bin/x.exe": b"x", "user.env": b"x"})
            names = [name for _, name, _ in worker.inspect_release(mixed, sha(mixed.read_bytes()), "1.4.1")]
            self.assertFalse([n for n in names if n.startswith("runtime/") or n == "user.env"])

    def test_apply_and_restore_in_a_cyrillic_path(self):
        with folder("Лаунчер с пробелами") as root:
            (root / "launcher").mkdir()
            (root / "launcher/a.py").write_bytes(b"old")
            stage = root / ".stage"
            (stage / "launcher").mkdir(parents=True)
            (stage / "launcher/a.py").write_bytes(b"new")
            (stage / "launcher/b.py").write_bytes(b"added")
            done = worker.apply(root, stage, ["launcher/a.py", "launcher/b.py"], root / "backup/launcher-1")
            self.assertEqual((root / "launcher/a.py").read_bytes(), b"new")
            worker.restore(done)
            self.assertEqual((root / "launcher/a.py").read_bytes(), b"old")
            self.assertFalse((root / "launcher/b.py").exists())

    def test_a_package_without_its_program_or_its_backend_is_refused(self):
        with folder() as base:
            for missing in ("CognacLauncher.exe", "launcher/cognac/pipe.py", "python/python.exe"):
                archive = launcher_zip(base / "x.zip")
                with zipfile.ZipFile(archive) as z:
                    files = {i.filename.removeprefix("Cognac/"): z.read(i) for i in z.infolist()}
                files.pop(missing)
                files["SHA256SUMS.txt"] = sums({k: v for k, v in files.items() if k != "SHA256SUMS.txt"})
                with zipfile.ZipFile(archive, "w") as z:
                    for name, data in files.items():
                        z.writestr("Cognac/" + name, data)
                with self.assertRaises(ValueError, msg=missing):
                    worker.inspect_release(archive, sha(archive.read_bytes()), "1.4.1")

    def test_the_program_is_found_under_its_former_names(self):
        with folder() as root:
            self.assertIsNone(worker.program(root))
            for name in ("VictoriaEngine.exe", "Cognac.exe", "CognacLauncher.exe"):     # each wins over those before
                (root / name).write_bytes(b"MZ")
                self.assertEqual(worker.program(root), root / name)

    def test_files_the_new_package_no_longer_has_go_to_the_backup_unless_changed(self):
        with folder() as root:
            files = {"Cognac.exe": b"starter", "launcher/victora/server.py": b"old entry", "docs/kept.md": b"kept",
                     "launcher/cognac/edited.py": b"as shipped"}
            for name, data in files.items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_bytes(data)
            (root / "SHA256SUMS.txt").write_bytes(sums(files) + f"{sha(b'x')}  runtime/bin/Cognac.exe\n".encode())
            (root / "runtime/bin").mkdir(parents=True)
            (root / "runtime/bin/Cognac.exe").write_bytes(b"x")                     # never the launcher's to remove
            (root / "launcher/cognac/edited.py").write_bytes(b"changed by the user")
            (root / "launcher/victora/mine.txt").write_bytes(b"the user's own")
            former = worker.listed_files(root)
            self.assertNotIn("runtime/bin/Cognac.exe", former)
            done = []
            worker.retire(root, former, {"docs/kept.md", "CognacLauncher.exe"}, root / "backup/launcher-1", done)
            self.assertFalse((root / "Cognac.exe").exists())
            self.assertFalse((root / "launcher/victora/server.py").exists())
            self.assertTrue((root / "launcher/victora/mine.txt").exists())
            self.assertTrue((root / "launcher/cognac/edited.py").exists())
            self.assertTrue((root / "docs/kept.md").exists())
            self.assertTrue((root / "runtime/bin/Cognac.exe").exists())
            self.assertEqual((root / "backup/launcher-1/Cognac.exe").read_bytes(), b"starter")
            worker.restore(done)
            self.assertEqual((root / "Cognac.exe").read_bytes(), b"starter")
            self.assertEqual((root / "launcher/victora/server.py").read_bytes(), b"old entry")


if __name__ == "__main__":
    unittest.main()
