#!/usr/bin/env python3
"""The Cognac Launcher as one program (launcher/cognac): the real server and all ten backend modules.

    python -I tests/test_cognac_integration.py

launcher/cognac/server.py is started as its own process in preview mode (--no-run: nothing is ever started, no
dialog, no Explorer) with a settings folder of its own in the temp folder (--settings-dir: the game folder, data,
mods and saves are small made-up trees in it) on a port the system picks. Then:

    - the page is served with its token, and every file index.html, the CSS and the page modules name is there;
    - every page module the shell loads exists, says its own id and is linked (its CSS) from index.html, and with
      Node.js on the PATH each JavaScript module passes `node --input-type=module --check`;
    - GET /api/state names every backend module "ok" and no state() failed;
    - EVERY route of every module (the route table of the same backend, built in this process) is called with
      plausible bodies, GETs first: each answer is the JSON envelope with the status expected, never a 5xx, and every
      background job a call starts ends without an internal error;
    - the cross-module wiring holds: the controls' and the mods folder's LEONIDA_* values reach config's one
      -MoreText, the runner's preview runs exactly config's command, the Tools page's "original title graphics" reaches
      config, the shell gets the Settings page's compact rail;
    - the server wrote no traceback.

Nothing of the user's is changed: the only real folders the sweep reads (never writes) are the runtime's logs and
captures folders and NVIDIA's shader cache folder, which the Tools and Storage pages list. Standard library only.
"""
from __future__ import annotations

import http.client
import importlib.util
import json
import glob
import os
import queue
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.parse

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
COGNAC = os.path.join(REPO, "launcher", "cognac")
WEB = os.path.join(COGNAC, "web")
SERVER = os.path.join(COGNAC, "server.py")
MODULES = ("install", "runtimes", "config", "hardware", "runner", "controls", "library", "maintenance", "shaders",
           "appearance", "components", "tuning", "transfers", "updates")
PAGES = ("home", "install", "components", "system", "tuning", "graphics", "shaders", "controls", "mods", "saves", "monitor",
         "logs", "tools", "storage", "settings", "about")
WINDOWS = os.name == "nt"


def _load(name: str, path: str):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def _write(path: str, data, binary: bool = False) -> None:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if binary:
        with open(path, "wb") as f:
            f.write(data)
    else:
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(data)


def _asav(kind: int, mode: int, body: bytes) -> bytes:
    """An ASAV-shaped blob as tests/test_leonida_saves.py makes one: a made-up header over made-up bytes."""
    head = bytearray(0x170)
    head[0:4] = b"ASAV"
    struct.pack_into("<7I", head, 4, 2, kind, mode, 0, 0x170, 0, 0x170 + len(body))
    struct.pack_into("<Q", head, 0x20, 1700000000)
    return bytes(head) + body


def _tiny_pe() -> bytes:
    """The headers of an empty 64-bit Windows program (no code, no game data): what the runtime check reads."""
    import struct
    head = bytearray(0x200)
    head[0:2] = b"MZ"
    struct.pack_into("<I", head, 0x3C, 0x80)
    head[0x80:0x84] = b"PE\0\0"
    struct.pack_into("<HHIIIHH", head, 0x84, 0x8664, 0, 0, 0, 0, 240, 0x22)
    struct.pack_into("<H", head, 0x98, 0x20B)
    return bytes(head)


def seed(tmp: str) -> dict:
    """The made-up tree: a game folder with a placeholder named as the title's executable (the headers of an empty
    64-bit program, no game data), a
    data folder with two save containers and a damaged cache file, a mods folder with a Lua mod and a broken
    manifest, and launcher.json naming them."""
    settings = os.path.join(tmp, "settings")
    data = os.path.join(settings, "data")
    mods = os.path.join(settings, "mods")
    game = os.path.join(tmp, "game")
    os.makedirs(game)
    _write(os.path.join(game, "game_scarlett_master.exe"), _tiny_pe(), binary=True)
    _write(os.path.join(settings, "launcher.json"),
           json.dumps({"game_dir": game, "data_dir": data, "mods_dir": mods}))
    _write(os.path.join(mods, "lua-clock", "mod.json"),
           json.dumps({"name": "Часы", "enabled": True, "script": "main.lua"}, ensure_ascii=False))
    _write(os.path.join(mods, "lua-clock", "main.lua"), "-- a test script\n")
    _write(os.path.join(mods, "broken", "mod.json"), "{ not json")
    saves = _load("leonida_saves_for_integration", os.path.join(REPO, "tools", "leonida_saves.py"))
    root = saves.saves_root(data)
    for name, blob in (("Player", _asav(2, 1, b'{"a":1}\r\n' * 40)),
                       ("SARC0015", _asav(1, 3, bytes((i * 167 + i // 7) % 256 for i in range(4096))))):
        version = os.path.join(root, "0009000000000001", "cfg", saves.container_dir_name(name), "v1")
        _write(os.path.join(version, "0"), blob, binary=True)
        _write(os.path.join(version, "1"), b"h" * 296, binary=True)
        _write(os.path.join(version, "manifest"),
               saves.build_manifest(name, name, ["Save Game Data", "Save Game Header"]), binary=True)
    # A leftover of a cut-short write, two hours old: the cache check finds it and the quarantine moves it.
    leftover = os.path.join(data, "cache-2", "shaders", "entry.tmp")
    _write(leftover, b"x", binary=True)
    old = time.time() - 7200
    os.utime(leftover, (old, old))
    # Something in the cache quarantine, for the clean-up that empties it.
    _write(os.path.join(data, "cache-quarantine", "20261201-000000", "old.bin"), b"y" * 10, binary=True)
    runtime = None
    if not os.path.isfile(os.path.join(REPO, "scripts", "play-d3d12.ps1")):
        # The launcher-only repository has no runtime of its own: a made-up Leonida package stands in for one (a
        # launch script that only declares its switches, and the headers of an empty 64-bit program carrying the
        # words of the runtime's command line; nothing of it can run).
        runtime = os.path.join(tmp, "runtime package")
        switches = ("Game", "Data", "SeriesS", "SeriesX", "Dlss", "NoDlss", "Lowest", "Resolution", "Stable", "Log",
                    "QuietLog", "FrameGen", "NoFrameGen", "FsrFrameGen", "FpsCap", "Sharpen", "TitleGraphics",
                    "Anisotropy", "TitleSet", "MoreText", "Fullscreen", "PresentScale", "RayTracing", "MotionBlur",
                    "NoPrecompile", "Capture", "Measure", "SkipMemoryCheck", "Build", "PrepareOnly", "Preset")
        _write(os.path.join(runtime, "scripts", "play-d3d12.ps1"),
               "param(\n" + ",\n".join(("    [ValidateSet('rtx3060-next')][string]$" if name == "Preset" else "    $")
                                       + name for name in switches) + "\n)\n")
        _write(os.path.join(runtime, "d3d12", "target", "play", "leonida.exe"),
               _tiny_pe() + b"\0pass --execute to start the title\0--console <series-s|series-x>\0LEONIDA_CACHE_DIR\0",
               binary=True)
    return {"settings": settings, "data": data, "mods": mods, "game": game, "runtime": runtime}


class Launcher:
    """server.py in its own process (preview mode, temp settings, a free port) and a client of it."""

    def __init__(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac-integration-")
        self.paths = seed(self.tmp)
        self.stderr_path = os.path.join(self.tmp, "server-stderr.txt")
        self._stderr = open(self.stderr_path, "wb")
        self.proc = subprocess.Popen(
            [sys.executable, "-I", SERVER, "--no-run", "--no-window", "--settings-dir", self.paths["settings"]]
            + (["--runtime", self.paths["runtime"]] if self.paths["runtime"] else []),
            stdout=subprocess.PIPE, stderr=self._stderr, stdin=subprocess.DEVNULL, cwd=REPO)
        lines: queue.Queue = queue.Queue()
        threading.Thread(target=self._pump, args=(lines,), daemon=True).start()
        self.port = None
        deadline = time.monotonic() + 60
        while self.port is None and time.monotonic() < deadline:
            try:
                line = lines.get(timeout=max(0.1, deadline - time.monotonic()))
            except queue.Empty:
                break
            if line is None:
                break
            found = re.search(r"cognac: http://127\.0\.0\.1:(\d+)/", line)
            if found:
                self.port = int(found.group(1))
        if self.port is None:
            self.close()
            raise RuntimeError("the launcher did not say its address: " + self.stderr())
        status, headers, page = self.raw("GET", "/")
        if status != 200:
            raise RuntimeError(f"GET / answered {status}")
        self.page = page.decode("utf-8")
        self.page_headers = headers
        self.token = re.search(r'<meta name="cognac-token" content="([^"]+)">', self.page).group(1)
        cookie = headers.get("Set-Cookie", "")
        self.cookie = re.search(r"(cognac_\d+=[^;]+)", cookie).group(1)
        self.calls: list[tuple[str, str]] = []

    def _pump(self, lines: queue.Queue) -> None:
        for raw in iter(self.proc.stdout.readline, b""):
            lines.put(raw.decode("utf-8", errors="replace"))
        lines.put(None)

    def raw(self, method: str, path: str, body: dict | None = None, token: bool = True) -> tuple[int, dict, bytes]:
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=120)
        try:
            headers = {"Host": f"127.0.0.1:{self.port}"}
            if token and getattr(self, "token", None):
                headers["X-Cognac-Token"] = self.token
            if getattr(self, "cookie", None):
                headers["Cookie"] = self.cookie
            data = None
            if method == "POST":
                data = json.dumps(body or {}).encode("utf-8")
                headers["Content-Type"] = "application/json"
                headers["Content-Length"] = str(len(data))
            conn.request(method, path, body=data, headers=headers)
            response = conn.getresponse()
            return response.status, {k: v for k, v in response.getheaders()}, response.read()
        finally:
            conn.close()

    def stderr(self) -> str:
        try:
            with open(self.stderr_path, encoding="utf-8", errors="replace") as f:
                return f.read()
        except OSError:
            return ""

    def close(self) -> None:
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(timeout=15)
        if self.proc.stdout:
            self.proc.stdout.close()
        self._stderr.close()


LAUNCHER: Launcher | None = None


def setUpModule():
    global LAUNCHER
    LAUNCHER = Launcher()


def tearDownModule():
    if LAUNCHER is not None:
        LAUNCHER.close()
        shutil.rmtree(LAUNCHER.tmp, ignore_errors=True)


def route_table() -> set:
    """Every (method, path) the launcher's backend answers: the server's own table, built here from the same files
    in a settings folder of its own (nothing is started: App() loads the modules and asks their routes)."""
    server = _load("cognac_server_for_route_table", SERVER)
    folder = tempfile.mkdtemp(prefix="cognac-routes-")
    try:
        app = server.App(settings_dir=folder, can_run=False)
        return set(app.routes)
    finally:
        shutil.rmtree(folder, ignore_errors=True)


class PageFiles(unittest.TestCase):
    """The page, its assets and the fourteen page modules, without a browser."""

    def setUp(self):
        self.launcher = LAUNCHER

    def test_the_page_carries_its_token_and_policy(self):
        self.assertTrue(re.fullmatch(r"[A-Za-z0-9_-]{20,}", self.launcher.token))
        policy = self.launcher.page_headers.get("Content-Security-Policy", "")
        self.assertIn("default-src 'none'", policy)
        self.assertIn("connect-src 'self'", policy)
        self.assertNotIn("<script>", self.launcher.page)       # no inline script: only <script src>
        self.assertNotIn("style=", self.launcher.page)

    def test_every_file_the_page_and_its_css_name_is_served(self):
        names = re.findall(r'(?:href|src)="(/[^"]+)"', self.launcher.page)
        self.assertTrue(names)
        seen = set()
        while names:
            name = names.pop()
            if name in seen:
                continue
            seen.add(name)
            status, headers, body = self.launcher.raw("GET", name)
            with self.subTest(file=name):
                self.assertEqual(status, 200)
            if name.endswith(".css"):
                for ref in re.findall(r"url\(\s*[\"']?(/[^\"')?#]+)", body.decode("utf-8")):
                    names.append(ref)

    def test_every_page_module_exists_is_referenced_and_says_its_id(self):
        with open(os.path.join(WEB, "js", "app.js"), encoding="utf-8") as f:
            app = f.read()
        with open(os.path.join(WEB, "index.html"), encoding="utf-8") as f:
            index = f.read()
        # A title is the English text of the code, t("Play"), that web/js/i18n.js shows in Russian.
        pages = re.findall(r'\{ id: "([a-z]+)", title: t\("[^"]+"\), icon: "[a-z-]+", order: \d+ \}', app)
        self.assertEqual(tuple(pages), PAGES)
        self.assertIn("import('./pages/' + file + '.js')", app)
        for page in ("overview","transfers","health","releases"):
            self.assertEqual(self.launcher.raw("GET", f"/js/pages/{page}.js")[0], 200)
        for page in pages:
            with self.subTest(page=page):
                script = os.path.join(WEB, "js", "pages", page + ".js")
                style = os.path.join(WEB, "css", "pages", page + ".css")
                self.assertTrue(os.path.isfile(script))
                self.assertTrue(os.path.isfile(style))
                self.assertIn(f'href="/css/pages/{page}.css"', index)
                with open(script, encoding="utf-8") as f:
                    text = f.read()
                self.assertRegex(text, r"export default \{")
                self.assertRegex(text, rf'\bid: "{page}"')
                self.assertRegex(text, r"\bmount\(el, ctx\)")
                status, headers, body = self.launcher.raw("GET", f"/js/pages/{page}.js")
                self.assertEqual(status, 200)
                self.assertTrue(headers.get("Content-Type", "").startswith("text/javascript"))
                # what a page names under the web folder is there
                for ref in sorted(set(re.findall(r'"(/(?:img|css|js)/[A-Za-z0-9_./-]+)"', text))):
                    self.assertEqual(self.launcher.raw("GET", ref)[0], 200, f"{page}.js names {ref}")

    def test_every_module_passes_node_check(self):
        node = shutil.which("node")
        if node is None:
            self.skipTest("Node.js is not on the PATH")
        folder = os.path.join(WEB, "js")
        files = sorted([os.path.join(folder, name) for name in os.listdir(folder) if name.endswith(".js")] +
                       [os.path.join(folder, "pages", name) for name in os.listdir(os.path.join(folder, "pages"))
                        if name.endswith(".js")])
        for path in files:
            with self.subTest(module=os.path.relpath(path, WEB)), open(path, "rb") as source:
                done = subprocess.run([node, "--input-type=module", "--check"], stdin=source, capture_output=True,
                                      timeout=60, check=False)
                self.assertEqual(done.returncode, 0, done.stderr.decode("utf-8", errors="replace"))


class Sweep(unittest.TestCase):
    """Every route of every module, as the pages call them, in preview mode."""

    @classmethod
    def setUpClass(cls):
        cls.launcher = LAUNCHER
        cls.routes = route_table()
        cls.called: set = set()
        cls.jobs: list[str] = []

    # ---- calling

    def call(self, method: str, path: str, body: dict | None = None, expect=(200,), route: str | None = None):
        """One request: the JSON envelope, the status expected, never a 5xx. Returns the answer's data (or message)."""
        url = path
        if method == "GET" and body:
            url = path + "?" + urllib.parse.urlencode(body)
        status, headers, payload = self.launcher.raw(method, url, body if method == "POST" else None)
        self.called.add((method, route or path))
        where = f"{method} {url} {json.dumps(body, ensure_ascii=False) if method == 'POST' else ''}"
        # A 5xx only where the caller names it (503: "not yet", as CONTRACT.md allows); a 500 is never named.
        if status not in (expect if isinstance(expect, tuple) else (expect,)) or status == 500:
            self.assertLess(status, 500, f"{where}: {payload[:300]!r}")
        self.assertTrue(headers.get("Content-Type", "").startswith("application/json"), where)
        envelope = json.loads(payload.decode("utf-8"))
        self.assertIsInstance(envelope, dict, where)
        self.assertIsInstance(envelope.get("ok"), bool, where)
        expected = expect if isinstance(expect, tuple) else (expect,)
        self.assertIn(status, expected, f"{where}: {envelope.get('message')}")
        if envelope["ok"]:
            self.assertEqual(status, 200, where)
            self.assertIsInstance(envelope.get("data"), dict, where)
            return envelope["data"]
        self.assertIsInstance(envelope.get("message"), str, where)
        self.assertTrue(envelope["message"].strip(), where)
        return {"_message": envelope["message"], "_status": status}

    def wait(self, data: dict, timeout: float = 180.0, cancel: bool = False) -> dict:
        """The job an answer started, followed to its end through GET /api/jobs/<id>: never an internal error."""
        self.assertIn("job", data)
        job_id = data["job"]
        self.jobs.append(job_id)
        if cancel:
            self.call("POST", f"/api/jobs/{job_id}/cancel", {}, route="/api/jobs/<id>/cancel")
        deadline = time.monotonic() + timeout
        job = {}
        while time.monotonic() < deadline:
            job = self.call("GET", f"/api/jobs/{job_id}", route="/api/jobs/<id>")
            if job.get("state") != "running":
                break
            time.sleep(0.2)
        self.assertNotEqual(job.get("state"), "running", f"job {job.get('name')} did not end")
        self.assertNotIn("Внутренняя ошибка", job.get("error") or "", job.get("name"))
        return job

    def shader_routes(self) -> None:
        """The Shader Center's routes in this preview tree, where no readiness check, preparation or game ever ran:
        the gate has no number (never a 0 made up), the cache actions need their confirm, and pause, resume, cancel
        and the process count are refused (409) because nothing runs."""
        def has(method: str, path: str) -> bool:
            return (method, path) in self.routes

        self.assertTrue(has("GET", "/api/shaders/gate"), "the gate is a route of the Shader Center")
        gate = self.call("GET", "/api/shaders/gate")
        self.assertLessEqual({"ready", "needed", "percent", "checked_unix", "stale", "profile"}, set(gate), gate)
        for key in ("ready", "needed", "percent", "checked_unix", "profile"):
            self.assertIsNone(gate[key], key)
        self.assertIsInstance(gate["stale"], list)
        self.assertIsInstance(self.call("GET", "/api/state")["shaders"], dict)
        if has("GET", "/api/shaders/ping"):
            self.assertEqual(self.call("GET", "/api/shaders/ping")["module"], "shaders")
        for path in ("/api/shaders/overview", "/api/shaders/runs"):
            if has("GET", path):
                self.call("GET", path)
        # (path, body, statuses): a cache action in preview answers what it would run (200), or its job, or says
        # why it cannot yet (409, or 503 before the start script has -CacheAction)
        posts = (
            ("/api/shaders/plan", {}, (200, 409, 503)),
            ("/api/shaders/check", {"deep": False}, (200, 409, 503)),
            ("/api/shaders/check", {"deep": True}, (200, 409, 503)),
            ("/api/shaders/repair", {}, (400,)),                                  # not confirmed
            ("/api/shaders/repair", {"confirm": True}, (200, 409, 503)),
            ("/api/shaders/prune", {}, (400,)),                                   # not confirmed
            ("/api/shaders/prune", {"confirm": True}, (200, 409, 503)),
            ("/api/shaders/prepare", {"mode": "nosuch"}, (400,)),
            ("/api/shaders/prepare", {"mode": "precompile", "rt": False, "jobs": 4, "until_minutes": 0},
             (200, 409, 503)),
            ("/api/shaders/prepare", {"mode": "full", "rt": True, "jobs": 14, "until_minutes": 60}, (200, 409, 503)),
            ("/api/shaders/pause", {}, (409,)),
            ("/api/shaders/resume", {}, (409,)),
            ("/api/shaders/jobs", {"n": 4}, (409,)),
            ("/api/shaders/cancel", {}, (409,)),
        )
        for path, body, expect in posts:
            if has("POST", path):
                answer = self.call("POST", path, body, expect=expect)
                if "job" in answer:
                    job = self.wait(answer)
                    self.assertIn(job["state"], ("done", "failed", "cancelled"), job)
        # A route the backend proper adds beyond these is still swept for a 5xx (with an empty body) until this test
        # names it with a plausible one.
        for method, path in sorted(self.routes - self.called):
            if path.startswith("/api/shaders/"):
                self.call(method, path, {}, expect=tuple(range(200, 500)))

    def more_text(self) -> list[str]:
        argv = self.call("GET", "/api/config/command")["argv"]
        if "-MoreText" not in argv:
            return []
        return argv[argv.index("-MoreText") + 1].split(";")

    # ---- the sweep (one test: the calls build on each other)

    def test_every_route_answers_in_the_envelope(self):
        c = self.call
        state = c("GET", "/api/state")
        self.assertEqual(state["app"]["modules"], {name: "ok" for name in MODULES})
        self.assertEqual(state["app"]["state_errors"], {})
        self.assertFalse(state["app"]["can_run"])
        self.assertTrue(state["app"]["isolated"])
        for name in MODULES:
            self.assertIsInstance(state.get(name), dict, name)
        c("GET", "/api/log", {"limit": "20"})
        c("GET", "/api/jobs")
        # updates: read from the last check, never the network in preview; nothing is installed in preview
        updates = c("GET", "/api/updates/status")
        self.assertEqual(updates["launcher"]["current"], state["app"]["version"]
                         if "version" in state["app"] else updates["launcher"]["current"])
        self.assertFalse(updates["busy"])
        c("POST", "/api/updates/apply", {"what": "all"}, expect=409)
        c("POST", "/api/updates/settings", {"auto": True, "channel": "stable", "interval_min": 45})
        c("POST", "/api/updates/settings", {"interval_min": 5}, expect=400)
        c("POST", "/api/updates/snooze", {"key": "1.4.1+1.4.0.0", "hours": 24})
        c("POST", "/api/updates/forget-result", {})
        c("POST", "/api/updates/version", {"tag": "v1.6.9"}, expect=409)  # no archive installs in preview
        checked = c("POST", "/api/updates/check", {})       # in preview no thread runs: the check answers offline
        self.assertIn("launcher", checked)

        # ---- reading: every GET of every module
        schema = c("GET", "/api/config/schema")
        self.assertTrue({"performance", "lite", "balanced", "quality", "rtx3060", "custom"} <=
                        {p["id"] for p in schema["profiles"]})
        c("GET", "/api/config/state")
        command = c("GET", "/api/config/command")
        # The first profile follows this PC: a Series S start, named (-SeriesS) or through the RTX-optimized preset
        # (an RTX 3060 12 GB with the play build: Play-VIctory.cmd's -Preset rtx3060-next, Series S itself).
        argv = command["argv"]
        self.assertTrue("-SeriesS" in argv or ("-Preset" in argv and argv[argv.index("-Preset") + 1] == "rtx3060-next"),
                        argv)
        self.assertEqual(c("GET", "/api/config/command", {"prepare": "1"})["argv"][-1], "-PrepareOnly")
        self.assertTrue(c("GET", "/api/config/command", {"dry": "1"})["preview"])
        facts = c("GET", "/api/hardware/facts")
        self.assertIn("sensors", facts)
        c("GET", "/api/hardware/facts", {"refresh": "1"})
        c("GET", "/api/hardware/history", {"seconds": "30"})
        c("GET", "/api/hardware/processes", {"limit": "5"})
        c("GET", "/api/hardware/processes", {"all": "1", "limit": "3"})
        c("GET", "/api/hardware/warnings")
        self.assertEqual(c("GET", "/api/hardware/warnings", {"console": "series-x"})["console"], "series-x")
        c("GET", "/api/hardware/warnings", {"console": "series-z"}, expect=400)
        c("GET", "/api/hardware/latest")
        # what the card can do: in preview the probe is never started (its job ends, saying so)
        caps = c("GET", "/api/hardware/capabilities")
        self.assertLessEqual({"capabilities", "error", "explain", "workers", "tiers"}, set(caps))
        self.assertIsNone(caps["capabilities"])
        self.assertGreaterEqual(caps["workers"]["count"], 1)
        job = self.wait(c("POST", "/api/hardware/capabilities/refresh", {}))
        self.assertEqual(job["state"], "done", job)
        self.assertFalse(job["result"]["ok"])
        c("POST", "/api/hardware/optimize", {"apply": False}, expect=(200, 409))
        # this PC as one account (backend/machine.py): the same answer every page reads
        pc = c("GET", "/api/hardware/pc")
        for key in ("adapters", "selected", "adapter", "used", "cpu", "ram", "display", "drives", "checks", "alerts",
                    "recommendation", "runtime", "source"):
            self.assertIn(key, pc)
        self.assertIn(pc["used"]["known"], (True, False))
        self.assertEqual({row["id"] for row in pc["checks"]}, {"gpu", "d3d12", "dlss", "fsr", "xess", "reflex", "fg"})
        self.assertTrue(pc["recommendation"]["label"])
        c("GET", "/api/hardware/pc", {"target": "1440p"})
        c("POST", "/api/hardware/pc/select", {"adapter": "pci-0000-0000-00000000-9"}, expect=404)
        self.assertIn(c("POST", "/api/hardware/pc/select", {"adapter": ""})["selected_by"], ("auto", None))

        # ---- the installation: the stand-in game folder and the data folder of this test's settings
        overview = c("GET", "/api/install/overview")
        self.assertEqual(overview["problems"], [], overview["problems"])
        self.assertTrue(overview["can_launch"])
        self.assertTrue(overview["game"]["ok"])
        self.assertEqual(os.path.normcase(overview["data"]["path"]), os.path.normcase(self.launcher.paths["data"]))
        self.assertEqual({row["id"] for row in overview["folders"]} >= {"data", "cache", "pipelines", "saves",
                                                                      "logs", "dxcache"}, True)
        found = c("POST", "/api/install/detect", {})
        self.assertEqual([g["source"] for g in found["game_dir"]], ['selected now'])
        c("POST", "/api/install/use", {"what": "game_dir", "index": 0})
        c("POST", "/api/install/use", {"what": "game_dir", "index": 99}, expect=404)
        c("POST", "/api/install/use", {"what": "mods_dir", "index": 0}, expect=400)
        sizes = self.wait(c("POST", "/api/install/cache-sizes", {}))
        self.assertEqual(sizes["state"], "done", sizes)
        c("POST", "/api/install/old-cache", {}, expect=400)                     # not confirmed
        c("POST", "/api/install/old-cache", {"confirm": True}, expect=404)      # there is no old cache
        c("POST", "/api/install/move-data", {}, expect=400)                     # not confirmed
        c("POST", "/api/install/move-data", {"confirm": True}, expect=409)      # no dialog in preview
        # the data folder's verified copy (CognacData): nothing is copied, switched or taken back unasked
        self.assertEqual(overview["migration"]["sources"], [])                  # this data folder has no older name
        c("POST", "/api/install/migrate-data", {}, expect=400)
        c("POST", "/api/install/migrate-data", {"confirm": True}, expect=400)   # no older folder named
        c("POST", "/api/install/migrate-data", {"confirm": True, "source": "nosuch", "target": "nosuch"}, expect=404)
        c("POST", "/api/install/migrate-choose", {"use": "new"}, expect=400)
        c("POST", "/api/install/migrate-choose", {"confirm": True, "use": "new"}, expect=409)
        c("POST", "/api/install/migrate-rollback", {}, expect=400)
        c("POST", "/api/install/migrate-rollback", {"confirm": True}, expect=409)
        self.assertIsNone(c("GET", "/api/install/former")["found"])     # no Cognac runtime is chosen here
        c("POST", "/api/install/former/take", {}, expect=400)
        c("POST", "/api/install/former/take", {"confirm": True, "source": "nosuch"}, expect=404)
        self.assertIsNone(c("POST", "/api/install/former/decline", {"source": "nosuch"})["found"])
        self.assertTrue(c("GET", "/api/state")["install"]["ok"])

        runner_state = c("GET", "/api/runner/state")
        self.assertFalse(runner_state["running"])
        self.assertTrue(runner_state["game_exe_present"])
        preflight = c("GET", "/api/runner/preflight")
        self.assertIsNone(preflight["refusal"])
        c("GET", "/api/runner/history", {"limit": "5"})
        c("GET", "/api/runner/log", {"limit": "10"})
        c("GET", "/api/controls/schema")
        c("GET", "/api/controls/state")
        c("GET", "/api/controls/devices")
        c("GET", "/api/controls/glyphs")
        c("GET", "/api/library/status")
        mods = c("GET", "/api/library/mods/list")
        self.assertEqual([m["folder"] for m in mods["mods"]], ["lua-clock"])
        self.assertEqual(len(mods["errors"]), 1)
        self.assertFalse(mods["runtime_reads_this"])
        self.assertTrue(mods["passed_as_env"])
        c("GET", "/api/library/mods/check")
        c("GET", "/api/library/mods/guide")
        c("GET", "/api/runtimes/frame")
        self.assertIn("builds", c("GET", "/api/library/saves/builds"))
        c("POST", "/api/library/saves/preview", {"kind": "build", "id": "missing"}, expect=404)
        c("POST", "/api/library/saves/transfer", {"token": "expired"}, expect=409)
        saves = c("GET", "/api/library/saves/list")
        containers = {item["name"]: item for item in saves["containers"]}
        self.assertEqual(set(containers), {"Player", "SARC0015"})
        player = containers["Player"]["id"]
        blob = c("GET", "/api/library/saves/blob", {"id": player, "index": "0"})
        self.assertFalse(blob["editable"])
        c("GET", "/api/library/saves/blob", {"id": "0/0/nosuch", "index": "0"}, expect=404)
        overview = c("GET", "/api/maintenance/overview")
        self.assertTrue(overview["game"]["exe"])
        c("GET", "/api/maintenance/verify")
        logs = c("GET", "/api/maintenance/logs")
        if logs["logs"]:
            c("GET", "/api/maintenance/logs/tail", {"id": logs["logs"][0]["id"], "lines": "20"})
        else:
            c("GET", "/api/maintenance/logs/tail", {"id": "play-none.log"}, expect=404)
        c("GET", "/api/maintenance/logs/last-error")
        c("GET", "/api/maintenance/reset/settings")
        c("GET", "/api/maintenance/storage")
        for kind in ("logs", "captures", "shader-cache"):
            c("GET", "/api/maintenance/cleanup", {"kind": kind})
        c("GET", "/api/maintenance/cleanup", {"kind": "saves"}, expect=400)
        c("GET", "/api/appearance/prefs")
        c("GET", "/api/appearance/steam")
        c("POST", "/api/appearance/steam", {"action":"add"}, expect=409)
        c("GET", "/api/appearance/editions")
        c("POST", "/api/appearance/editions", {"ultimateEdition":True, "viceCityPack":True,"action":"select"}, expect=409)
        folders = c("GET", "/api/appearance/folders")
        self.assertTrue(folders["game_dir"]["ok"])
        c("GET", "/api/appearance/about")
        c("GET", "/api/appearance/licence", expect=(200, 404))
        c("GET", "/media/appearance/background", expect=404)
        c("GET", "/api/nosuch/route", expect=404, route="(unknown)")

        # ---- config
        c("POST", "/api/config/profile", {"id": "performance"})
        self.assertEqual(c("GET", "/api/config/state")["profile"], "performance")
        c("POST", "/api/config/profile", {"id": "nosuch"}, expect=404)
        c("POST", "/api/config/option", {"id": "lod_scale", "value": 0.6})
        c("POST", "/api/config/option", {"id": "fps_cap", "value": 20})
        c("POST", "/api/config/option", {"id": "ray_tracing", "value": True}, expect=409)
        c("POST", "/api/config/option", {"id": "nosuch", "value": 1}, expect=404)
        dry = c("POST", "/api/config/dry-run", {})
        self.assertTrue(dry["preview"])
        self.assertEqual(dry["would_run"][-1], "-DryRun")
        c("POST", "/api/config/reset", {}, expect=400)                                # not confirmed
        c("POST", "/api/config/reset", {"confirm": True})

        # ---- controls, and their words in config's -MoreText (beside the profile's own: the RTX-optimized
        # profile passes LEONIDA_FPS_CAP_CUTSCENE=25, as Play-VIctory.cmd does)
        own = self.more_text()
        c("POST", "/api/controls/option", {"name": "mouse_sensitivity", "value": 1.5})
        c("POST", "/api/controls/option", {"values": {"mouse_invert_y": True}})
        c("POST", "/api/controls/option", {"name": "nosuch", "value": 1}, expect=400)
        c("POST", "/api/controls/bind", {"context": "foot", "action": "W", "key": "Up", "dry_run": True})
        c("POST", "/api/controls/bind", {"context": "foot", "action": "W", "key": "Up"})
        words = self.more_text()
        self.assertIn("LEONIDA_MOUSE_SENSITIVITY=1.5", words)
        self.assertIn("LEONIDA_MOUSE_INVERT_Y=1", words)
        self.assertTrue(any(word.startswith("LEONIDA_KBM_REMAP=") and "Up:W" in word for word in words), words)
        self.assertIn("LEONIDA_MODS=" + self.launcher.paths["mods"], words)
        self.assertEqual(sum(1 for word in words if word.startswith("LEONIDA_MOUSE_SENSITIVITY=")), 1)
        wired = c("GET", "/api/controls/state")["wired"]
        self.assertTrue(wired["ok"], wired)
        c("POST", "/api/controls/unbind", {"action": "W", "key": "Up"})
        c("POST", "/api/controls/remap", {"text": "Up:W,W:None"})
        c("POST", "/api/controls/remap", {"pairs": []})
        c("POST", "/api/controls/reset", {"what": "all"}, expect=400)                 # not confirmed
        c("POST", "/api/controls/reset", {"what": "all", "confirm": True})
        self.assertEqual(self.more_text(), own)

        # ---- runner: preview starts run exactly config's command, through the active runtime (the launcher's own
        # checkout here), with PowerShell by its full path; nothing runs, so nothing stops
        command = c("GET", "/api/config/command")["argv"]
        played = c("POST", "/api/runner/play", {})
        self.assertTrue(played["preview"])
        self.assertEqual(played["would_run"][1:], command[1:])
        self.assertTrue(os.path.isabs(played["would_run"][0]), played["would_run"][0])
        self.assertEqual(os.path.basename(played["would_run"][0]).lower(), "powershell.exe")
        self.assertEqual(c("GET","/api/hardware/presentmon")["items"],[])
        c("POST","/api/hardware/presentmon",{},expect=409)
        c("POST","/api/hardware/presentmon/export",{},expect=409)
        self.assertTrue(c("GET","/api/transfers/queue")["disabled"])
        c("POST","/api/transfers/queue",{"action":"rate","rate":512},expect=400)
        c("GET","/api/runtimes/profiles")
        c("POST","/api/runtimes/profiles",{})
        c("POST","/api/components/library",{"id":"xess"},expect=400)
        c("POST","/api/components/setup",{"id":"all"},expect=409)
        c("POST","/api/components/toggle",{"id":"dlss","control":"upscaler","enabled":True},expect=409)
        c("POST","/api/components/rollback",{},expect=409)
        self.assertEqual(c("GET", "/api/components/list")["items"], [])
        self.assertTrue(c("GET", "/api/components/version")["preview"])
        c("POST", "/api/components/open", {"id":"sdl"}, expect=400)
        c("POST", "/api/components/install", {"id":"sdl"}, expect=409)
        c("POST", "/api/components/update", {}, expect=409)
        extra = c("GET", "/api/components/experimental")
        self.assertEqual(extra["root"], "")                                    # no Cognac package is active here
        self.assertTrue(extra["frame_warp"]["download"])
        self.assertTrue(all(row["download_size"] > 0 for row in extra["neural"]["files"]))
        self.assertEqual({row["state_text"] for row in extra["neural"]["matrix"] if row["backend"]}, {"не проверено"})
        self.assertEqual({item["state"] for item in extra["neural"]["files"]}, {"unknown"})
        # the library of Frame Warp is imported like those of Neural Rendering (taken by its Authenticode signature)
        self.assertEqual([(item["id"], item["state"]) for item in extra["frame_warp"]["files"]], [("latewarp", "unknown")])
        c("GET", "/api/components/experimental", {"refresh": "1"})
        c("POST", "/api/components/import", {"id": "latewarp"}, expect=409)              # nothing is installed in preview
        c("POST", "/api/components/import", {"id": "nr"}, expect=409)                    # nothing is installed in preview
        c("POST", "/api/components/import", {"id": "nosuch"}, expect=404)
        c("POST", "/api/components/remove", {"id": "nr"}, expect=400)                    # not confirmed
        c("POST", "/api/components/remove", {"id": "nr", "confirm": True}, expect=409)   # no removal in preview
        self.assertFalse(c("GET", "/api/runtimes/pc")["active"])
        self.assertFalse(c("GET", "/api/runtimes/cognac")["active"])
        c("POST", "/api/runtimes/cognac", {"scale":"0.5"}, expect=409)
        c("POST", "/api/runtimes/cognac/reset", {}, expect=400)                          # not confirmed
        c("POST", "/api/runtimes/cognac/reset", {"confirm": True}, expect=409)           # no Cognac package here
        self.assertEqual(c("GET", "/api/runtimes/notices"), {"alerts": [], "safe_offer": None})

        # ---- tuning ("Подбор настроек"): the hardware is shown whatever the runtime; a plan needs a Cognac package
        tuning = c("GET", "/api/tuning/state")
        self.assertFalse(tuning["active"])
        self.assertIsNone(tuning["plan"])
        self.assertEqual(tuning["pc"]["selected"], pc["selected"])
        self.assertEqual([goal["value"] for goal in tuning["wish"]["goals"]], ["quality", "balance", "smooth"])
        self.assertTrue(tuning["manual"]["lists"]["cards"])
        c("GET", "/api/tuning/state", {"refresh": "1"})
        self.assertEqual(c("POST", "/api/tuning/wish", {"goal": "balance", "target": "1440p", "fps_cap": 60})["wish"]["goal"], "balance")
        c("POST", "/api/tuning/wish", {"goal": "fastest"}, expect=400)
        by_hand = c("POST", "/api/tuning/manual", {"enabled": True, "card": "NVIDIA GeForce RTX 4060", "ram_gb": 16, "cpu": "6/12"})
        self.assertEqual((by_hand["manual"]["enabled"], by_hand["manual"]["vram_gb"]), (True, 8))
        c("POST", "/api/tuning/manual", {"enabled": True, "card": "No Such Card"}, expect=400)
        c("POST", "/api/tuning/manual", {"enabled": False})
        c("POST", "/api/tuning/select", {"adapter": ""})
        c("POST", "/api/tuning/select", {"display": "\\\\.\\NOSUCH"}, expect=404)
        c("POST", "/api/tuning/apply", {}, expect=400)                                   # not confirmed
        c("POST", "/api/tuning/apply", {"confirm": True}, expect=409)                    # no Cognac package here
        c("POST", "/api/tuning/undo", {"confirm": True}, expect=409)                     # nothing was applied
        c("POST", "/api/tuning/save-profile", {"name": "Мой 2К"}, expect=409)
        c("POST", "/api/tuning/save-profile", {"name": "../x"}, expect=400)
        c("POST", "/api/tuning/profile/apply", {"name": "нет такого", "confirm": True}, expect=404)
        c("POST", "/api/tuning/profile/delete", {"name": "нет такого"}, expect=400)
        c("POST", "/api/tuning/profile/delete", {"name": "нет такого", "confirm": True}, expect=404)
        self.assertFalse(c("GET", "/api/tuning/launch-check")["active"])
        self.assertEqual(c("GET", "/api/state")["tuning"]["goal"], "balance")
        runtime_list = c("GET", "/api/runtimes/list")
        self.assertEqual(runtime_list["runtimes"][0]["adapter"], "leonida-script")
        self.assertTrue(runtime_list["runtimes"][0]["active"])
        active_id = runtime_list["active"]
        self.assertEqual(c("GET", "/api/runtimes/preflight")["problems"], [])
        self.assertEqual(c("POST", "/api/runtimes/recheck", {})["active"], active_id)
        self.assertEqual(c("POST", "/api/runtimes/activate", {"id": active_id})["active"], active_id)
        c("POST", "/api/runtimes/activate", {"id": "nosuch"}, expect=404)
        c("POST", "/api/runtimes/add", {"kind": "nosuch"}, expect=400)
        self.assertTrue(c("POST", "/api/runtimes/scan", {"where": "drives"})["preview"])
        c("POST", "/api/runtimes/open-folder", {"id": active_id})
        c("POST", "/api/runtimes/forget", {"id": "nosuch"}, expect=404)
        prepared = c("POST", "/api/runner/play", {"prepare_only": True})
        self.assertEqual(prepared["would_run"][-1], "-PrepareOnly")
        c("POST", "/api/runner/stop", {}, expect=409)
        c("POST", "/api/runner/restore-last-good", {}, expect=404)
        c("POST", "/api/runner/open-log", {}, expect=404)
        self.assertFalse(c("GET", "/api/state")["runner"]["running"])

        # ---- library
        c("POST", "/api/library/mods/enable", {"folder": "lua-clock", "enabled": False})
        self.assertFalse(c("GET", "/api/library/mods/list")["mods"][0]["enabled"])
        c("POST", "/api/library/mods/enable", {"folder": "lua-clock", "enabled": True})
        c("POST", "/api/library/mods/enable", {"folder": "broken", "enabled": True}, expect=(404, 409))
        self.assertTrue(c("POST", "/api/library/mods/open", {})["preview"])
        backup = self.wait(c("POST", "/api/library/saves/backup", {}))
        self.assertEqual(backup["state"], "done", backup.get("error"))
        name = backup["result"]["backup"]
        c("POST", "/api/library/saves/restore", {"name": name}, expect=400)          # not confirmed
        restored = self.wait(c("POST", "/api/library/saves/restore", {"name": name, "confirm": True}))
        self.assertEqual(restored["state"], "done", restored.get("error"))
        copy = c("POST", "/api/library/saves/duplicate", {"id": player, "name": "Player.copy"})
        c("POST", "/api/library/saves/duplicate", {"id": player, "name": "bad name"}, expect=400)
        c("POST", "/api/library/saves/delete", {"id": copy["id"]}, expect=400)          # not confirmed
        c("POST", "/api/library/saves/delete", {"id": copy["id"], "confirm": True})
        c("POST", "/api/library/saves/export", {"id": player, "index": 0}, expect=409)  # no dialog in preview
        c("POST", "/api/library/saves/import", {"id": player, "index": 0, "confirm": True}, expect=409)
        self.assertTrue(c("POST", "/api/library/saves/open", {"what": "backups"})["preview"])

        # ---- maintenance
        if glob.glob(os.path.join(REPO, "game", "xbox-*.json")):
            verify = self.wait(c("POST", "/api/maintenance/verify", {"mode": "quick"}))
            self.assertEqual(verify["state"], "done", verify.get("error"))
        else:   # the launcher-only repository has no package manifest: nothing to check against
            c("POST", "/api/maintenance/verify", {"mode": "quick"}, expect=404)
        scan = self.wait(c("POST", "/api/maintenance/cache/scan", {}))
        self.assertEqual(scan["state"], "done", scan.get("error"))
        self.assertEqual(scan["result"]["damaged_count"], 1)
        c("POST", "/api/maintenance/cache/quarantine", {"scan": scan["result"]["id"]}, expect=400)   # not confirmed
        moved = self.wait(c("POST", "/api/maintenance/cache/quarantine",
                            {"scan": scan["result"]["id"], "confirm": True}))
        self.assertEqual(moved["state"], "done", moved.get("error"))
        self.assertEqual(moved["result"]["moved"], 1)
        c("POST", "/api/maintenance/cache/quarantine", {"scan": "stale", "confirm": True}, expect=409)
        self.assertTrue(c("POST", "/api/maintenance/open", {"what": "settings"})["preview"])
        c("POST", "/api/maintenance/open", {"what": "nosuch"}, expect=404)
        report = self.wait(c("POST", "/api/maintenance/report", {}))
        self.assertEqual(report["state"], "done", report.get("error"))
        self.assertNotIn(self.launcher.paths["game"], report["result"]["text"])   # the game folder is named, not shown
        c("POST", "/api/maintenance/report/save", {}, expect=409)                   # no dialog in preview
        for action in ("dry-run", "prepare"):
            answer = c("POST", "/api/maintenance/run", {"action": action})
            self.assertTrue(answer["preview"])
        buildable = os.path.isfile(os.path.join(REPO, "d3d12", "scripts", "build-nvidia.ps1"))
        for action in ("build", "build-play", "get-dlss"):
            c("POST", "/api/maintenance/run", {"action": action}, expect=400)          # not confirmed
            if WINDOWS and action != "get-dlss" and not buildable:
                # The launcher's own folder is no Leonida checkout: nothing to build, said so (409).
                c("POST", "/api/maintenance/run", {"action": action, "confirm": True}, expect=409)
            elif WINDOWS:   # (the build and the DLSS download are Windows scripts: refused elsewhere)
                self.assertTrue(c("POST", "/api/maintenance/run", {"action": action, "confirm": True})["preview"])
            else:
                c("POST", "/api/maintenance/run", {"action": action, "confirm": True}, expect=400)
        c("POST", "/api/maintenance/reset/title-graphics", {"confirm": True})
        graphics = c("GET", "/api/config/state")
        self.assertEqual(graphics["options"]["title_graphics"], "original")
        command = c("GET", "/api/config/command")["argv"]
        self.assertEqual(command[command.index("-TitleGraphics") + 1], "original")
        for left_out in ("-Anisotropy", "-TitleSet", "-MotionBlur"):    # nothing written over the first file
            self.assertNotIn(left_out, command)
        c("POST", "/api/maintenance/reset/settings", {"confirm": True})
        plan = c("GET", "/api/maintenance/cleanup", {"kind": "quarantine"})
        self.assertGreaterEqual(plan["count"], 1)
        c("POST", "/api/maintenance/cleanup", {"plan": plan["plan"]}, expect=400)     # not confirmed
        cleaned = self.wait(c("POST", "/api/maintenance/cleanup", {"plan": plan["plan"], "confirm": True}))
        self.assertEqual(cleaned["state"], "done", cleaned.get("error"))
        c("POST", "/api/maintenance/cleanup", {"plan": plan["plan"], "confirm": True}, expect=409)   # once only
        counted = self.wait(c("POST", "/api/maintenance/storage/scan", {}), cancel=True)
        self.assertIn(counted["state"], ("done", "cancelled"))
        if WINDOWS:     # in preview the desktop shortcut is only described
            self.assertTrue(c("POST", "/api/maintenance/shortcut", {})["preview"])
        else:
            c("POST", "/api/maintenance/shortcut", {}, expect=400)
        # "Compare A/B" and the last session's hitches (backend/compare.py, registered by maintenance). This launcher
        # has no Cognac package active and no comparison prepared: every route answers, and nothing is started.
        compared = c("GET", "/api/maintenance/compare")
        self.assertEqual((compared["current"], compared["running"], compared["left_changed"]), (None, None, None))
        self.assertFalse(compared["can_run"])
        c("GET", "/api/maintenance/compare", {"id": "nosuch"}, expect=404)            # no such comparison remembered
        c("POST", "/api/maintenance/compare/new", {}, expect=400)                       # the kind is not named
        c("POST", "/api/maintenance/compare/new", {"kind": "profiles", "a": "metro", "b": "metro", "runtime": "x"},
          expect=400)                                                                   # the same side twice
        c("POST", "/api/maintenance/compare/start", {}, expect=400)                     # the side is not named
        c("POST", "/api/maintenance/compare/start", {"side": "A"}, expect=409)          # nothing is prepared
        c("POST", "/api/maintenance/compare/skip", {"session": "nosuch"}, expect=404)
        self.assertIsNone(c("POST", "/api/maintenance/compare/restore", {})["text"])    # nothing was left changed
        self.assertEqual(c("GET", "/api/maintenance/last-session"), {"active": False})

        # ---- shaders (the Shader Center). The stub answers ping and gate; the backend proper (written alongside)
        # adds the routes CONTRACT.md and the Shader Center's plan name: each is called here once the table has it,
        # with what its page sends. Nothing runs in preview, so no preparation can be paused, resumed or cancelled.
        self.shader_routes()

        # ---- appearance, and what the shell reads of it
        c("POST", "/api/appearance/set", {"accent": "cyan", "ui_scale": 1.1, "compact": True})
        look = c("GET", "/api/state")["appearance"]
        self.assertEqual((look["accent"], look["ui_scale"], look["compact"]), ("cyan", 1.1, True))
        c("POST", "/api/appearance/set", {"accent": "nosuch"}, expect=400)
        c("POST", "/api/appearance/set", {"background": "picture"}, expect=409)          # no picture chosen
        c("POST", "/api/appearance/pick-picture", {}, expect=409)                       # no dialog in preview
        c("POST", "/api/appearance/forget-picture", {})
        c("POST", "/api/appearance/pick-folder", {"what": "game_dir"}, expect=409)
        # (The mods folder, not the data folder: the data folder's default is the user's real one.)
        c("POST", "/api/appearance/reset-folder", {"what": "mods_dir"})
        self.assertTrue(c("POST", "/api/appearance/open-folder", {"what": "settings"})["preview"])
        c("POST", "/api/appearance/reset", {}, expect=400)                              # not confirmed
        c("POST", "/api/appearance/reset", {"confirm": True})

        # ---- jobs
        jobs = c("GET", "/api/jobs")["jobs"]
        self.assertTrue(set(self.jobs) <= {job["id"] for job in jobs})
        for job in jobs:
            self.assertNotEqual(job["state"], "running", job["name"])
        c("GET", "/api/jobs/j000000000000", expect=404, route="/api/jobs/<id>")

        # ---- after all of it
        state = c("GET", "/api/state")
        self.assertEqual(state["app"]["state_errors"], {})
        self.assertEqual(state["app"]["modules"], {name: "ok" for name in MODULES})

        # every route of every module was called (the table has every module's: it was not built half)
        for name in MODULES:
            self.assertTrue(any(path.startswith(f"/api/{name}/") for _method, path in self.routes), name)
        missing = sorted(f"{method} {path}" for method, path in self.routes - self.called)
        self.assertEqual(missing, [], "routes the sweep does not call: add them with a plausible body")
        self.assertNotIn("Traceback", self.launcher.stderr())


class ZServerLog(unittest.TestCase):
    """Last (by name): after every call above, the server's console has no traceback."""

    def test_no_traceback(self):
        text = LAUNCHER.stderr()
        self.assertNotIn("Traceback", text, text[-4000:])
        self.assertIsNone(LAUNCHER.proc.poll(), "the server ended by itself")


if __name__ == "__main__":
    unittest.main()
