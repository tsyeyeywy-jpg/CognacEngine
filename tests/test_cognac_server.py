#!/usr/bin/env python3
"""The Cognac Launcher's server and its shared backend (launcher/cognac/server.py, backend/common.py).

    python -I tests/test_cognac_server.py

Everything runs on 127.0.0.1 on a port the system picks, with a settings folder of its own in the temp folder and
can_run False: nothing is started, nothing of the user's settings is read or written, nothing goes to the internet.
Most tests serve small backend modules written here (one that works, one that does not import, one whose state
fails), so that what is tested is the server, not the other agents' modules; one test loads the real ones and only
checks that /api/state answers with all ten named.

Covered: the page is served with the token, the cookie and the CSP; every file the page names is served; /api needs
the token; a foreign Host, Origin or Sec-Fetch-Site is refused; static paths cannot leave the web folder; the JSON
envelope and its errors; body limits; a failing module does not break /api/state; the event stream delivers what is
published; jobs report progress, end with a result and can be cancelled; read_json/write_json round-trip and survive
a corrupt file; the event bus never blocks; the argument checks and the small Windows helpers; the fourteen pages and
ten modules the shell registers, with the Shader Center («Шейдеры») between «Графика» and «Управление», and the
shapes its backend gives the other modules (gate, control).
"""
from __future__ import annotations

import contextlib
import http.client
import importlib.util
import io
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import types
import unittest

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
COGNAC = os.path.join(REPO, "launcher", "cognac")
WEB = os.path.join(COGNAC, "web")
# The shell's pages in the order app.js lists them, and the backend modules in their load order.
PAGES = ("home", "install", "components", "system", "tuning", "graphics", "shaders", "controls", "mods", "saves", "monitor",
         "logs", "tools", "storage", "settings", "about")
MODULES = ("install", "runtimes", "config", "hardware", "runner", "controls", "library", "maintenance", "shaders",
           "appearance", "components", "tuning", "transfers", "updates")


def _load(name: str, path: str):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


server = _load("cognac_server_under_test", os.path.join(COGNAC, "server.py"))
common = sys.modules["cognac_common"]

# Backend modules for the tests: a sound one, one that does not import, one whose state(ctx) fails.
ALPHA = '''
import sys
common = sys.modules["cognac_common"]
ApiError = common.ApiError
STARTED = []

def routes(ctx):
    def fail(_q):
        raise ApiError("Проверка: так нельзя.", status=409, reason="test")
    def crash(_q):
        return 1 / 0
    return {
        ("GET", "/api/alpha/ping"): lambda q: {"module": "alpha", "query": q},
        ("POST", "/api/alpha/echo"): lambda body: {"echo": body},
        ("GET", "/api/alpha/fail"): fail,
        ("GET", "/api/alpha/crash"): crash,
        ("GET", "/api/alpha/nan"): lambda _q: {"value": float("nan")},
    }

def state(ctx):
    return {"n": 1, "text": "привет"}

def start(ctx):
    STARTED.append(True)
'''
BROKEN = 'raise RuntimeError("сломан нарочно")\n'
BADSTATE = '''
def routes(ctx):
    return {("GET", "/api/badstate/ping"): lambda _q: {"ok": 1}}

def state(ctx):
    raise ValueError("state failed on purpose")
'''


def write(path: str, text: str) -> None:
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


class Running:
    """An App served on 127.0.0.1:<free port> in a thread, with a temp settings folder; close() ends it. `modules`
    are (name, text) pairs written here; `real` names modules of the checkout's own backend folder instead."""

    def __init__(self, modules: tuple | None = None, start: bool = True, real: tuple | None = None):
        self.tmp = tempfile.mkdtemp(prefix="cognac-test-")
        kwargs = {}
        if real is not None:
            kwargs = {"modules": tuple(real)}
        elif modules is not None:
            backend = os.path.join(self.tmp, "backend")
            os.makedirs(backend)
            for name, text in modules:
                write(os.path.join(backend, name + ".py"), text)
            kwargs = {"backend_dir": backend, "modules": tuple(name for name, _text in modules)}
        self.app = server.App(settings_dir=os.path.join(self.tmp, "settings"), can_run=False, **kwargs)
        self.httpd = self.app.serve(0)
        self.port = self.app.port
        self.thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)
        self.thread.start()
        if start:
            self.app.start()
        self.token = self.app.token
        self.cookie = f"{self.app.cookie_name}={self.token}"

    def raw(self, method: str, path: str, headers: dict | None = None, body: bytes | None = None,
            host: str | None = "default") -> tuple[int, dict, bytes]:
        """A request with exactly the headers given (Host too: None leaves it out)."""
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        try:
            conn.putrequest(method, path, skip_host=True, skip_accept_encoding=True)
            if host == "default":
                host = f"127.0.0.1:{self.port}"
            if host is not None:
                conn.putheader("Host", host)
            for name, value in (headers or {}).items():
                conn.putheader(name, value)
            conn.endheaders(body)
            response = conn.getresponse()
            data = response.read()
            return response.status, {k.lower(): v for k, v in response.getheaders()}, data
        finally:
            conn.close()

    def get(self, path: str, token: bool = True, headers: dict | None = None) -> tuple[int, dict, bytes]:
        sent = dict(headers or {})
        if token:
            sent["X-Cognac-Token"] = self.token
        return self.raw("GET", path, sent)

    def post(self, path: str, payload: object = None, token: bool = True, raw: bytes | None = None,
             headers: dict | None = None) -> tuple[int, dict, bytes]:
        data = raw if raw is not None else json.dumps(payload if payload is not None else {}).encode("utf-8")
        sent = {"Content-Type": "application/json", "Content-Length": str(len(data))}
        sent.update(headers or {})
        if token:
            sent["X-Cognac-Token"] = self.token
        return self.raw("POST", path, sent, data)

    def close(self) -> None:
        self.app.stop()
        self.httpd.shutdown()
        self.httpd.server_close()
        shutil.rmtree(self.tmp, ignore_errors=True)


def envelope(data: bytes) -> dict:
    return json.loads(data.decode("utf-8"))


class ServerTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        # The server prints the tracebacks of the modules that fail here on purpose (broken, badstate, crash): they
        # are kept out of the test output. unittest's own report goes to the stream it was given at its start.
        cls.quiet = contextlib.ExitStack()
        cls.quiet.enter_context(contextlib.redirect_stderr(io.StringIO()))
        cls.run_ = Running(modules=(("alpha", ALPHA), ("broken", BROKEN), ("badstate", BADSTATE)))

    @classmethod
    def tearDownClass(cls):
        cls.run_.close()
        cls.quiet.close()

    # ---- the page

    def test_page_has_the_token_the_cookie_and_the_csp(self):
        run = self.run_
        status, headers, body = run.raw("GET", "/")
        self.assertEqual(status, 200)
        text = body.decode("utf-8")
        self.assertIn(f'<meta name="cognac-token" content="{run.token}">', text)
        self.assertNotIn(server.TOKEN_META, text, "the empty token tag must be replaced")
        self.assertEqual(headers["content-security-policy"], server.CSP)
        self.assertIn("default-src 'none'", server.CSP)
        self.assertIn("script-src 'self'", server.CSP)
        self.assertIn("frame-ancestors 'none'", server.CSP)
        cookie = headers["set-cookie"]
        self.assertIn(run.cookie, cookie)
        self.assertIn("HttpOnly", cookie)
        self.assertIn("SameSite=Strict", cookie)
        self.assertEqual(headers["cache-control"], "no-store")
        self.assertEqual(headers["x-content-type-options"], "nosniff")
        self.assertTrue(headers["content-type"].startswith("text/html"))

    def test_index_has_the_token_tag_and_nothing_inline(self):
        with open(os.path.join(WEB, "index.html"), encoding="utf-8") as f:
            text = f.read()
        self.assertEqual(text.count(server.TOKEN_META), 1)
        self.assertIsNone(re.search(r"<script(?![^>]*\bsrc=)[^>]*>", text), "an inline script: the CSP forbids it")
        self.assertNotIn("<style", text)
        self.assertIsNone(re.search(r"\sstyle=", text), "a style attribute: the CSP forbids it")
        self.assertIsNone(re.search(r"\son[a-z]+=", text), "an inline event handler: the CSP forbids it")
        self.assertIsNone(re.search(r"(?:src|href)=\"(?:https?:)?//", text), "the page names another site")

    def test_every_file_the_page_names_is_served(self):
        run = self.run_
        with open(os.path.join(WEB, "index.html"), encoding="utf-8") as f:
            refs = re.findall(r'(?:href|src)="(/[^"#]+)"', f.read())
        with open(os.path.join(WEB, "css", "tokens.css"), encoding="utf-8") as f:
            refs += re.findall(r'url\("(/fonts/[^"]+)"\)', f.read())
        refs += [f"/js/{name}.js" for name in ("app", "api", "ui", "icons", "format")]
        refs += [f"/js/pages/{name}.js" for name in PAGES] + [f"/css/pages/{name}.css" for name in PAGES]
        self.assertIn("/js/app.js", refs)
        self.assertGreaterEqual(len([r for r in refs if r.startswith("/fonts/")]), 4)
        kinds = {".css": "text/css", ".js": "text/javascript", ".svg": "image/svg+xml", ".ttf": "font/ttf",
                 ".png": "image/png", ".ico": "image/x-icon"}
        for ref in sorted(set(refs)):
            status, headers, _body = run.get(ref, token=False)
            self.assertEqual(status, 200, ref)
            self.assertTrue(headers["content-type"].startswith(kinds[os.path.splitext(ref)[1]]), ref)
            self.assertEqual(headers["cache-control"], "no-store", ref)

    def test_a_picture_may_not_run_script(self):
        status, headers, _body = self.run_.get("/img/logo.svg", token=False)
        self.assertEqual(status, 200)
        self.assertEqual(headers["content-security-policy"], server.CSP_SVG)
        self.assertNotIn("script", server.CSP_SVG)

    def test_hello_answers_without_the_token(self):
        status, _headers, body = self.run_.raw("GET", "/hello")
        self.assertEqual(status, 200)
        self.assertEqual(envelope(body)["data"]["app"], "cognac-launcher")

    # ---- who may ask

    def test_api_needs_the_token(self):
        run = self.run_
        status, _h, body = run.get("/api/state", token=False)
        self.assertEqual(status, 403)
        self.assertFalse(envelope(body)["ok"])
        status, _h, _b = run.get("/api/state", token=False, headers={"X-Cognac-Token": "x" + run.token})
        self.assertEqual(status, 403)
        status, _h, _b = run.get("/api/state", token=False, headers={"Cookie": run.cookie})
        self.assertEqual(status, 403, "the cookie alone is not enough for /api")
        status, _h, body = run.get("/api/state")
        self.assertEqual(status, 200)
        self.assertTrue(envelope(body)["ok"])
        status, _h, _b = run.post("/api/alpha/echo", {"a": 1}, token=False)
        self.assertEqual(status, 403)

    def test_a_foreign_host_is_refused(self):
        run = self.run_
        token = {"X-Cognac-Token": run.token}
        for host in ("evil.example", f"evil.example:{run.port}", "127.0.0.1.evil.example", "192.168.1.2",
                     f"127.0.0.1:{run.port}:1"):
            status, _h, _b = run.raw("GET", "/api/state", token, host=host)
            self.assertEqual(status, 403, host)
            status, _h, _b = run.raw("GET", "/", host=host)
            self.assertEqual(status, 403, host)
        for host in (f"127.0.0.1:{run.port}", f"localhost:{run.port}", f"[::1]:{run.port}"):
            status, _h, _b = run.raw("GET", "/api/state", token, host=host)
            self.assertEqual(status, 200, host)

    def test_another_site_is_refused(self):
        run = self.run_
        for origin in ("http://evil.example", "null", f"http://127.0.0.1:{run.port + 1}", f"https://127.0.0.1:{run.port}",
                       f"http://evil.example:{run.port}"):
            status, _h, _b = run.get("/api/state", headers={"Origin": origin})
            self.assertEqual(status, 403, origin)
            status, _h, _b = run.post("/api/alpha/echo", {}, headers={"Origin": origin})
            self.assertEqual(status, 403, origin)
        status, _h, _b = run.get("/api/state", headers={"Sec-Fetch-Site": "cross-site"})
        self.assertEqual(status, 403)
        status, _h, _b = run.get("/api/state", headers={"Origin": f"http://127.0.0.1:{run.port}",
                                                         "Sec-Fetch-Site": "same-origin"})
        self.assertEqual(status, 200)

    def test_origin_allowed(self):
        self.assertTrue(server.origin_allowed(None, 8791))
        self.assertTrue(server.origin_allowed("http://127.0.0.1:8791", 8791))
        self.assertTrue(server.origin_allowed("http://localhost:8791", 8791))
        for origin in ("null", "", "http://127.0.0.1:8792", "https://127.0.0.1:8791", "http://127.0.0.1:8791/x",
                       "file://", "http://evil.example:8791", "http://127.0.0.1"):
            self.assertFalse(server.origin_allowed(origin, 8791), origin)

    def test_static_paths_cannot_leave_the_web_folder(self):
        run = self.run_
        for path in ("/../server.py", "/css/../../server.py", "/%2e%2e/server.py", "/css/%2e%2e/%2e%2e/server.py",
                     "/..%5cserver.py", "/css/..%2f..%2fserver.py", "/C:/Windows/win.ini", "//etc/passwd",
                     "/index.html::$DATA", "/js/app.js.", "/.hidden.css", "/CON.css", "/css/NUL.css", "/server.py",
                     "/backend/common.py", "/js/app.py", "/js/%61pp.js", "/img/", "/css/./tokens.css",
                     "/css\\..\\..\\server.py", "/web/index.html"):
            status, _headers, body = run.raw("GET", path)
            self.assertEqual(status, 404, path)
            self.assertFalse(envelope(body)["ok"], path)
        self.assertIsNotNone(server.static_file(WEB, "/js/app.js"))
        for path in ("/../server.py", "/js/../app.js", "/js/app.js/", "js/app.js", "/js//app.js", "", "/",
                     "/x" * 200 + ".js", None):
            self.assertIsNone(server.static_file(WEB, path), path)

    def test_only_the_four_fonts(self):
        run = self.run_
        for name in server.FONTS:
            status, headers, body = run.raw("GET", f"/fonts/{name}")
            self.assertEqual(status, 200, name)
            self.assertEqual(headers["content-type"], "font/ttf")
            self.assertGreater(len(body), 10000)
        for path in ("/fonts/ChakraPetch-OFL.txt", "/fonts/SHA256SUMS", "/fonts/../serve.py", "/fonts/",
                     "/fonts/%2e%2e/serve.py"):
            status, _h, _b = run.raw("GET", path)
            self.assertEqual(status, 404, path)

    # ---- /api

    def test_the_envelope(self):
        run = self.run_
        status, _h, body = run.get("/api/alpha/ping?x=1&y=%D0%B4")
        self.assertEqual(status, 200)
        self.assertEqual(envelope(body), {"ok": True, "data": {"module": "alpha", "query": {"x": "1", "y": "д"}}})
        status, _h, body = run.get("/api/alpha/fail")
        self.assertEqual(status, 409)
        self.assertEqual(envelope(body), {"ok": False, "message": "Проверка: так нельзя.", "details": {"reason": "test"}})
        with contextlib.redirect_stderr(io.StringIO()):     # the handler's traceback is expected
            status, _h, body = run.get("/api/alpha/crash")
        self.assertEqual(status, 500)
        self.assertTrue(envelope(body)["message"].startswith("Internal launcher error"), envelope(body)["message"])
        status, _h, body = run.get("/api/alpha/nan")
        self.assertEqual(envelope(body)["data"], {"value": None})
        status, _h, _b = run.get("/api/alpha/echo")
        self.assertEqual(status, 405)
        status, _h, _b = run.get("/api/alpha/nothing")
        self.assertEqual(status, 404)
        status, _h, body = run.get("/api/broken/ping")
        self.assertEqual(status, 503)
        self.assertIn("broken", envelope(body)["message"])

    def test_post_bodies(self):
        run = self.run_
        status, _h, body = run.post("/api/alpha/echo", {'text': 'yes', "n": [1, 2]})
        self.assertEqual(status, 200)
        self.assertEqual(envelope(body)["data"], {"echo": {'text': 'yes', "n": [1, 2]}})
        status, _h, body = run.post("/api/alpha/echo", raw=b"")
        self.assertEqual(envelope(body)["data"], {"echo": {}})
        status, _h, _b = run.post("/api/alpha/echo", raw=b"x" * (server.MAX_BODY + 1))
        self.assertEqual(status, 413)
        for raw in (b"not json", b"[1, 2]", b"\xff\xfe", b'"text"'):
            status, _h, _b = run.post("/api/alpha/echo", raw=raw)
            self.assertEqual(status, 400, raw)
        status, _h, _b = run.raw("POST", "/api/alpha/echo", {"X-Cognac-Token": run.token})
        self.assertEqual(status, 411)
        status, _h, _b = run.post("/hello", {})
        self.assertEqual(status, 404)

    def test_a_failing_module_does_not_break_the_state(self):
        status, _h, body = self.run_.get("/api/state")
        self.assertEqual(status, 200)
        data = envelope(body)["data"]
        app = data["app"]
        self.assertEqual(app["modules"]["alpha"], "ok")
        self.assertTrue(app["modules"]["broken"].startswith("error: RuntimeError"), app["modules"])
        self.assertIn("сломан нарочно", app["modules"]["broken"])
        self.assertEqual(app["modules"]["badstate"], "ok")
        self.assertIn("ValueError", app["state_errors"]["badstate"])
        self.assertEqual(data["alpha"], {"n": 1, "text": "привет"})
        self.assertEqual(data["badstate"], {})
        self.assertEqual(data["broken"], {})
        self.assertFalse(app["can_run"])
        self.assertTrue(app["isolated"])
        self.assertEqual(app["version"], common.VERSION)
        self.assertIn(app["platform"], ("windows", "linux"))
        self.assertEqual(sys.modules["cognac_alpha"].STARTED, [True], "start(ctx) is called")
        status, _h, body = self.run_.get("/api/badstate/ping")
        self.assertEqual(status, 200, "a module whose state fails still answers its routes")

    # ---- events

    def _events(self, cookie: str | None):
        sock = socket.create_connection(("127.0.0.1", self.run_.port), timeout=10)
        request = f"GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{self.run_.port}\r\nAccept: text/event-stream\r\n"
        if cookie:
            request += f"Cookie: {cookie}\r\n"
        sock.sendall((request + "\r\n").encode("ascii"))
        stream = sock.makefile("rb")
        status = int(stream.readline().split()[1])
        while stream.readline() not in (b"\r\n", b"\n", b""):
            pass
        return sock, stream, status

    @staticmethod
    def _next_event(stream) -> dict:
        while True:
            line = stream.readline()
            if not line:
                raise AssertionError("the event stream ended")
            if line.startswith(b"data: "):
                return json.loads(line[6:].decode("utf-8"))

    def test_the_event_stream_delivers_what_is_published(self):
        sock, stream, status = self._events(None)
        sock.close()
        self.assertEqual(status, 403, "the stream needs the cookie")
        sock, stream, status = self._events(self.run_.cookie)
        try:
            self.assertEqual(status, 200)
            hello = self._next_event(stream)
            self.assertEqual(hello["topic"], "hello")
            bus = self.run_.app.ctx.bus
            deadline = time.monotonic() + 5
            while bus.count() < 1 and time.monotonic() < deadline:
                time.sleep(0.02)
            seq = bus.publish("toast", {"text": "Проверка связи", "kind": "ok"})
            event = self._next_event(stream)
            self.assertEqual(event, {"topic": "toast", "data": {"text": "Проверка связи", "kind": "ok"}, "seq": seq})
            self.run_.app.ctx.log("строка один", "строка два")
            event = self._next_event(stream)
            self.assertEqual(event["topic"], "log")
            self.assertEqual(event["data"], ["строка один", "строка два"])
            status, _h, body = self.run_.get("/api/log")
            self.assertEqual(envelope(body)["data"]["lines"][-2:], ["строка один", "строка два"])
        finally:
            sock.close()

    # ---- jobs

    def test_a_job_reports_progress_and_can_be_cancelled(self):
        run = self.run_
        jobs = run.app.ctx.jobs
        stopped = threading.Event()

        def endless(progress):
            progress.on_cancel(stopped.set)
            i = 0
            while True:
                i += 1
                progress(i, 1000, f"шаг {i}")
                if progress.wait(0.01):
                    progress.check()

        job_id = jobs.start("endless", endless, title="Бесконечное задание")
        with self.assertRaises(common.ApiError) as again:
            jobs.start("endless", endless)
        self.assertEqual(again.exception.status, 409)
        deadline = time.monotonic() + 5
        job = None
        while time.monotonic() < deadline:
            status, _h, body = run.get(f"/api/jobs/{job_id}")
            self.assertEqual(status, 200)
            job = envelope(body)["data"]
            if job["done"]:
                break
            time.sleep(0.02)
        self.assertEqual(job["state"], "running")
        self.assertEqual(job["total"], 1000)
        self.assertEqual(job["title"], "Бесконечное задание")
        status, _h, _b = run.get(f"/api/jobs/{job_id}/cancel")
        self.assertEqual(status, 405, "cancelling is a POST")
        status, _h, body = run.post(f"/api/jobs/{job_id}/cancel", {})
        self.assertEqual(status, 200)
        self.assertTrue(envelope(body)["data"]["cancel_requested"])
        self.assertTrue(stopped.wait(5), "on_cancel hooks run")
        ended = jobs.wait(job_id, 5)
        self.assertEqual(ended["state"], "cancelled")
        self.assertIsNotNone(ended["ended"])
        status, _h, body = run.get("/api/jobs")
        self.assertIn(job_id, [j["id"] for j in envelope(body)["data"]["jobs"]])

    def test_a_job_keeps_its_result_or_its_error(self):
        run = self.run_
        jobs = run.app.ctx.jobs

        def adds(progress):
            total = 0
            for i in range(1, 4):
                progress(i, 3, f"{i}")
                total += i
            return {"sum": total}

        def fails(_progress):
            raise common.ApiError("Файл не найден: проверка.")

        def crashes(_progress):
            return [1, 2]      # not a dict: a mistake of the job

        done = jobs.wait(jobs.start("adds", adds, title="Сложение"), 5)
        self.assertEqual((done["state"], done["result"], done["done"], done["total"]), ("done", {"sum": 6}, 3, 3))
        status, _h, body = run.get(f"/api/jobs/{done['id']}")
        self.assertEqual(envelope(body)["data"]["result"], {"sum": 6})
        failed = jobs.wait(jobs.start("fails", fails), 5)
        self.assertEqual((failed["state"], failed["error"]), ("failed", "Файл не найден: проверка."))
        with contextlib.redirect_stderr(io.StringIO()):     # the job's traceback is expected
            broken = jobs.wait(jobs.start("crashes", crashes), 5)
        self.assertEqual(broken["state"], "failed")
        self.assertIn("TypeError", broken["error"])
        status, _h, body = run.get("/api/jobs/j0123456789ab")
        self.assertEqual(status, 404)
        status, _h, _b = run.post("/api/jobs/j0123456789ab/cancel", {})
        self.assertEqual(status, 404)
        status, _h, _b = run.get("/api/jobs/../state")
        self.assertEqual(status, 404)


class ContextFilesTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac-ctx-")
        self.ctx = common.Context(settings_dir=self.tmp, can_run=False)

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_a_settings_folder_of_its_own(self):
        self.assertTrue(self.ctx.isolated)
        settings = self.ctx.settings()
        self.assertTrue(settings["data_dir"].startswith(self.tmp))
        self.assertTrue(settings["mods_dir"].startswith(self.tmp))
        kept = self.ctx.update_settings(game_dir=os.path.join(self.tmp, "game"))
        self.assertEqual(kept["game_dir"], os.path.join(self.tmp, "game"))
        self.assertEqual(self.ctx.game_dir(), os.path.join(self.tmp, "game"))
        self.assertFalse(self.ctx.game_running(), "an isolated context never looks at the PC's processes")

    def test_read_write_round_trip(self):
        data = {"accent": "pink", 'text': "привет", "list": [1, 2.5, None, True]}
        self.ctx.write_json("prefs", data)
        self.assertEqual(self.ctx.read_json("prefs", {}), data)
        self.assertEqual(self.ctx.read_json("prefs.json", {}), data)
        with open(os.path.join(self.tmp, "prefs.json"), "rb") as f:
            raw = f.read()
        self.assertNotIn(b"\r\n", raw)
        self.assertIn("привет".encode("utf-8"), raw)
        self.assertEqual([name for name in os.listdir(self.tmp) if name.endswith(".part")], [])
        changed = self.ctx.update_json("counter", {"n": 0}, lambda d: {"n": d["n"] + 1})
        self.assertEqual(changed, {"n": 1})
        self.assertEqual(self.ctx.read_json("counter", {}), {"n": 1})

    def test_a_missing_corrupt_or_wrong_file_gives_the_default(self):
        default = {"a": 1}
        self.assertEqual(self.ctx.read_json("missing", default), default)
        self.assertIsNot(self.ctx.read_json("missing", default), default, "a copy, not the default itself")
        path = os.path.join(self.tmp, "broken.json")
        with open(path, "wb") as f:
            f.write(b'{"a": 1,,, \xff')
        self.assertEqual(self.ctx.read_json("broken", default), default)
        self.assertTrue(os.path.isfile(path + ".corrupt"), "what was there is kept to be looked at")
        self.ctx.write_json("broken", {"a": 2})
        self.assertEqual(self.ctx.read_json("broken", default), {"a": 2})
        write(os.path.join(self.tmp, "listed.json"), "[1, 2]\n")
        self.assertEqual(self.ctx.read_json("listed", default), default)
        self.assertEqual(self.ctx.read_json("listed", []), [1, 2])

    def test_names_are_plain(self):
        for name in ("../escape", "a/b", "a\\b", "", ".hidden", "x" * 80, "con fig"):
            with self.assertRaises(ValueError, msg=name):
                self.ctx.write_json(name, {})
        with self.assertRaises(TypeError):
            self.ctx.write_json("notjson", {"x": object()})

    def test_a_run_elsewhere_is_seen_without_tasklist(self):
        """Outside tests ctx.game_running() looks at the run's status file, then at the process list through the
        hardware module (one system call); core.game_running (tasklist) only when that cannot be asked."""
        asked = []
        status_path = os.path.join(self.tmp, "Leonida", "run-status.json")
        fake_core = types.SimpleNamespace(
            local_data_dir=lambda: self.tmp,
            read_status=lambda path: common.read_json_file(path, None) if path == status_path else None,
            game_running=lambda: asked.append("tasklist") or True)
        real_core = self.ctx.core
        self.ctx.core = fake_core
        self.ctx.isolated = False
        try:
            rows = []
            self.ctx.modules["hardware"] = types.SimpleNamespace(process_rows=lambda: (rows, "ntquery"))
            self.assertFalse(self.ctx.game_running())
            rows.append({"name": "Leonida.exe", "pid": 7})
            self.assertTrue(self.ctx.game_running())
            rows.clear()
            common.write_json_file(status_path, {"pid": os.getpid(), "phases": {}, "ended": None, "exit_code": None,
                                                 "updated_unix_ms": time.time() * 1000})
            self.assertTrue(self.ctx.game_running(), "a fresh status file of a live process")
            common.write_json_file(status_path, {"pid": os.getpid(), "phases": {}, "ended": "closed",
                                                 "updated_unix_ms": time.time() * 1000})
            self.assertFalse(self.ctx.game_running(), "a run that says it ended")
            self.assertEqual(asked, [])
            self.ctx.modules["hardware"] = types.SimpleNamespace(process_rows=lambda: ([], "none"))
            self.assertTrue(self.ctx.game_running())
            self.assertEqual(asked, ["tasklist"])
        finally:
            self.ctx.core = real_core
            self.ctx.isolated = True
            self.ctx.modules.pop("hardware", None)

    def test_the_refusal_names_a_shader_preparation(self):
        self.ctx.modules["runner"] = types.SimpleNamespace(is_running=lambda: True, busy_kind=lambda: "prepare")
        with self.assertRaises(common.ApiError) as refused:
            self.ctx.require_no_game("clear the cache")
        self.assertEqual(refused.exception.status, 409)
        self.assertTrue(refused.exception.message.startswith('Shader preparation is running'), refused.exception.message)
        self.ctx.modules["runner"] = types.SimpleNamespace(is_running=lambda: True, busy_kind=lambda: "play")
        with self.assertRaises(common.ApiError) as refused:
            self.ctx.require_no_game("clear the cache")
        self.assertEqual(refused.exception.message, "The game is running: close it to clear the cache.")
        self.ctx.modules["runner"] = types.SimpleNamespace(is_running=lambda: False, busy_kind=lambda: None)
        self.ctx.require_no_game("clear the cache")

    def test_preview_starts_nothing(self):
        with self.assertRaises(common.ApiError) as refused:
            common.run_process(self.ctx, ["cmd", "/c", "echo", "x"])
        self.assertEqual(refused.exception.status, 409)
        self.assertEqual(refused.exception.details["would_run"], ["cmd", "/c", "echo", "x"])
        self.assertEqual(common.preview(["a", 1]), {"preview": True, "would_run": ["a", "1"]})
        self.assertEqual(self.ctx.open_folder(self.tmp), {"preview": True, "would_open": self.tmp})
        with self.assertRaises(common.ApiError):
            self.ctx.pick_folder('Folder')


class BusTest(unittest.TestCase):
    def test_publish_never_waits_for_a_page(self):
        bus = common.EventBus(limit=3)
        slow = bus.subscribe()
        began = time.monotonic()
        for i in range(1000):
            bus.publish("sample", {"i": i})
        self.assertLess(time.monotonic() - began, 2.0)
        self.assertEqual(len(slow), 3)
        self.assertEqual(slow.take_lost(), 997)
        self.assertEqual(slow.take_lost(), 0)
        seq, topic, text = slow.get(0)
        self.assertEqual(topic, "sample")
        self.assertEqual(json.loads(text), {"topic": "sample", "data": {"i": 997}, "seq": seq})
        self.assertEqual(bus.last("sample"), {"i": 999})
        self.assertEqual(len(slow), 2)
        self.assertEqual(bus.count(), 1)
        bus.unsubscribe(slow)
        self.assertEqual(bus.count(), 0)
        self.assertTrue(bus.ever())
        bus.publish("sample", {"i": "after"})
        self.assertEqual(len(slow), 2, "a page that left is told nothing more")

    def test_topics_and_data_are_checked(self):
        bus = common.EventBus()
        for topic in ("", "Toast", "a b", "x" * 40, None):
            with self.assertRaises(ValueError, msg=topic):
                bus.publish(topic, {})
        with self.assertRaises(TypeError):
            bus.publish("toast", {"x": object()})
        listener = bus.subscribe()
        bus.publish("sample", {"v": float("inf")})
        self.assertEqual(json.loads(listener.get(0)[2])["data"], {"v": None})


class HelpersTest(unittest.TestCase):
    def test_arguments(self):
        body = {"s": " текст ", "n": "12", "f": "0,4", "b": "true", "c": "quality", "z": None}
        self.assertEqual(common.arg_str(body, "s"), "текст")
        self.assertEqual(common.arg_int(body, "n", lo=0, hi=20), 12)
        self.assertEqual(common.arg_float(body, "f", lo=0, hi=1), 0.4)
        self.assertIs(common.arg_bool(body, "b"), True)
        self.assertEqual(common.arg_choice(body, "c", ("quality", "balanced")), "quality")
        self.assertEqual(common.arg_int(body, "z", 5), 5)
        self.assertEqual(common.arg_str({}, "missing", ""), "")
        for call in (lambda: common.arg_str({}, "missing"), lambda: common.arg_int(body, "n", hi=10),
                     lambda: common.arg_int({"n": True}, "n"), lambda: common.arg_float({"f": "nan"}, "f"),
                     lambda: common.arg_bool({"b": "maybe"}, "b"), lambda: common.arg_choice({"c": 8}, "c", ("8",)),
                     lambda: common.arg_str({"s": "x" * 20}, "s", max_len=10)):
            with self.assertRaises(common.ApiError) as refused:
                call()
            self.assertEqual(refused.exception.status, 400)
            self.assertRegex(refused.exception.message, "[A-Za-z]{3}", "the message is for the user")

    def test_processes_windows_memory_and_disks(self):
        self.assertTrue(common.process_alive(os.getpid()))
        for pid in (0, -1, True, "1", None):
            self.assertFalse(common.process_alive(pid), pid)
        self.assertEqual(common.find_windows(0), [])
        self.assertEqual(common.find_windows(-5), [])
        self.assertFalse(common.close_window(0))
        tmp = tempfile.mkdtemp(prefix="cognac-disk-")
        try:
            usage = common.disk_usage(os.path.join(tmp, "not", "made", "yet"))
            self.assertEqual(os.path.normcase(usage["path"]), os.path.normcase(tmp))
            self.assertGreater(usage["total_mb"], 0)
            self.assertEqual(usage["used_mb"] + usage["free_mb"], usage["total_mb"])
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
        memory = common.memory_status()
        if not common.WINDOWS:
            self.assertIsNone(memory)
            return
        self.assertEqual(set(memory), {"ram_total_mb", "ram_free_mb", "commit_limit_mb", "commit_free_mb"})
        self.assertGreater(memory["ram_total_mb"], 512)
        self.assertLessEqual(memory["ram_free_mb"], memory["ram_total_mb"])
        self.assertLessEqual(memory["commit_free_mb"], memory["commit_limit_mb"])
        self.assertIsInstance(common.find_windows(os.getpid(), visible_only=False), list)

    def test_quiet_run(self):
        code, out = common.quiet_run([sys.executable, "-I", "-X", "utf8", "-c", "print('да')"])
        self.assertEqual((code, out.strip()), (0, "да"))
        self.assertEqual(common.quiet_run(["this-program-does-not-exist-cognac"]), (None, ""))

    @unittest.skipUnless(common.WINDOWS, "job objects and process handles are Windows'")
    def test_a_helper_child_ends_with_the_launcher(self):
        # A process stands in for the launcher: it starts a child that would sleep for a minute, puts it into the
        # job of kill_with_launcher, says its pid and ends. Windows must end the child with it (the nvidia-smi
        # sampler and a tool's command are such children; the game never is).
        code = (
            "import importlib.util, subprocess, sys\n"
            "spec = importlib.util.spec_from_file_location('cognac_common', sys.argv[1])\n"
            "common = importlib.util.module_from_spec(spec); sys.modules['cognac_common'] = common\n"
            "spec.loader.exec_module(common)\n"
            "child = subprocess.Popen([sys.executable, '-I', '-c', 'import time; time.sleep(60)'],\n"
            "                         stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,\n"
            "                         creationflags=common.NO_WINDOW)\n"
            "print(child.pid, common.kill_with_launcher(child), flush=True)\n")
        done = subprocess.run([sys.executable, "-I", "-c", code, os.path.join(COGNAC, "backend", "common.py")],
                              capture_output=True, text=True, timeout=60, check=False)
        self.assertEqual(done.returncode, 0, done.stderr)
        pid_text, put = done.stdout.split()
        self.assertEqual(put, "True")
        pid = int(pid_text)
        for _ in range(100):
            if not common.process_alive(pid):
                break
            time.sleep(0.1)
        self.assertFalse(common.process_alive(pid), "the child outlived the process that put it into the job")

    @unittest.skipUnless(common.WINDOWS, "process handles are Windows'")
    def test_a_pinned_process(self):
        pinned = common.open_process(os.getpid())
        self.assertIsNotNone(pinned)
        self.assertTrue(pinned.alive())
        pinned.close()
        self.assertFalse(pinned.alive(), "a closed pin answers nothing")
        child = subprocess.Popen([sys.executable, "-I", "-c", "pass"], stdin=subprocess.DEVNULL,
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        pin = common.open_process(child.pid)
        child.wait(30)
        if pin is not None:     # (opened before it ended: the pin sees it end, and holds its number meanwhile)
            for _ in range(50):
                if not pin.alive():
                    break
                time.sleep(0.05)
            self.assertFalse(pin.alive())
            pin.close()
        for pid in (0, -1, True, "1", None):
            self.assertIsNone(common.open_process(pid), pid)


class StopTest(unittest.TestCase):
    def test_stopping_the_app_cancels_its_jobs(self):
        run = Running(modules=(("alpha", ALPHA),))
        ended = []
        try:
            def work(progress):
                progress.on_cancel(lambda: ended.append("the command's tree"))
                while not progress.wait(0.05):
                    pass
                progress.check()

            job = run.app.ctx.jobs.start("long", work, title="Долгое задание")
            run.app.stop(wait=5.0)
            self.assertEqual(run.app.ctx.jobs.get(job)["state"], "cancelled")
            self.assertEqual(ended, ["the command's tree"], "its on_cancel ended what it ran")
            run.app.stop()      # a second stop (the console's handler and the main loop both call it) is nothing
        finally:
            run.close()

    def test_the_console_watch_is_offered(self):
        self.assertTrue(callable(server.watch_console))
        self.assertEqual((server.CTRL_BREAK_EVENT, server.CTRL_CLOSE_EVENT), (1, 2))


class RealModulesTest(unittest.TestCase):
    """The backend modules of the checkout (the other agents' work): whatever state they are in, /api/state answers
    and names all ten."""

    def test_state_names_every_module(self):
        tmp = tempfile.mkdtemp(prefix="cognac-real-")
        try:
            app = server.App(settings_dir=tmp, can_run=False)
            state = app.state()
            self.assertEqual(set(state["app"]["modules"]), set(common.MODULES))
            for name, status in state["app"]["modules"].items():
                if status != "ok":
                    print(f"\nnote: backend module {name}: {status}", file=sys.stderr)
            json.dumps(state)
        finally:
            shutil.rmtree(tmp, ignore_errors=True)


def _read_web(*parts: str) -> str:
    with open(os.path.join(WEB, *parts), encoding="utf-8") as f:
        return f.read()


def _ru(english: str) -> str:
    """The Russian the page shows for an English text of its code (web/js/i18n/ru.js, the catalog web/js/i18n.js
    reads); the English itself when the catalog lacks it."""
    text = _read_web("js", "i18n", "ru.js")
    catalog = json.loads(text[text.index("export default") + len("export default"):].strip().rstrip(";"))
    return catalog.get(english, english)


class ShellRegistrationTest(unittest.TestCase):
    """Desktop pages and backend modules. The Shader Center stands
    between «Графика» and «Управление» on the rail, its module between maintenance and appearance."""

    def test_the_ten_modules_in_their_order(self):
        self.assertEqual(common.MODULES, MODULES)

    def test_the_shell_lists_desktop_pages(self):
        app_js = _read_web("js", "app.js")
        # The titles are English in the code, t("Shaders"), and Russian on the page by the catalog.
        entries = [(page, title, icon, order) for page, title, icon, order in
                   re.findall(r'\{ id: "([a-z]+)", title: t\("([^"]+)"\), icon: "([a-z-]+)", order: (\d+) \}', app_js)]
        self.assertEqual(tuple(entry[0] for entry in entries), PAGES)
        self.assertIn(("shaders", "Shaders", "shader", "25"), entries)
        extensions = re.findall(r'\{id:"([a-z]+)", title:"([^"]+)", icon:"([a-z-]+)", order:(\d+)\}', app_js)
        self.assertEqual(tuple(row[0] for row in extensions), ("health", "transfers", "releases"))
        entries += extensions
        self.assertEqual(len({row[0] for row in entries}), 19)
        for name, _, _, _ in entries:
            self.assertTrue(os.path.isfile(os.path.join(WEB, "js", "pages", name + ".js")), name)
        orders = [int(entry[3]) for entry in entries]
        self.assertEqual(len(set(orders)), len(orders), "two pages share an order")
        rail = [entry[1] for entry in sorted(entries, key=lambda entry: int(entry[3]))]
        at = rail.index('Shaders')
        self.assertEqual(rail[at - 1:at + 2], ['Graphics', 'Shaders', 'Controls'])
        names = re.search(r"const MODULE_NAMES = \{(.*?)\};", app_js, re.S)
        self.assertIsNotNone(names, "app.js names the modules for its banner")
        self.assertEqual(sorted(re.findall(r"\b([a-z]+): t\(\"", names.group(1))), sorted(MODULES))
        shaders = re.search(r'\bshaders: t\("([^"]+)"\)', names.group(1))
        self.assertIsNotNone(shaders)
        self.assertEqual(shaders.group(1), "Shaders")
        self.assertRegex(_read_web("js", "icons.js"), r"\bshader: '", "the rail's icon is drawn")

    def test_index_links_every_page_style_once(self):
        index = _read_web("index.html")
        self.assertEqual(tuple(re.findall(r'href="/css/pages/([a-z]+)\.css"', index)), PAGES + ("overview", "releases"))

    def test_the_page_module_says_its_place(self):
        # app.js takes a page module's own title, icon and order over its list's: the two must agree.
        text = _read_web("js", "pages", "shaders.js")
        for pattern in (r'\bid: "shaders"', r'\bicon: "layers"', r"\border: 25\b",
                        r"export default \{", r"\bmount\(el, ctx\)"):
            self.assertRegex(text, pattern)
        title = re.search(r'\btitle: t\("([^"]+)"\),\s*icon: "layers"', text)
        self.assertIsNotNone(title, "the page names its title for the rail")
        self.assertEqual(title.group(1), "Shaders")
        self.assertTrue(os.path.isfile(os.path.join(WEB, "css", "pages", "shaders.css")))


class ShaderCenterTest(unittest.TestCase):
    """The Shader Center's backend as the other modules and the pages use it (CONTRACT.md), loaded alone from the
    checkout with a settings folder of its own: its routes answer in the envelope; gate() has its shape and, with no
    readiness check ever run there, no number (never a 0 made up); control() checks its request and, with no shader
    preparation running, refuses and writes no control file."""

    GATE_KEYS = {"ready", "needed", "percent", "checked_unix", "stale", "profile"}
    STALE_WORDS = {"driver", "runtime", "profile", "settings"}

    @classmethod
    def setUpClass(cls):
        cls.run_ = Running(real=("shaders",))
        cls.ctx = cls.run_.app.ctx
        cls.module = cls.ctx.module("shaders")

    @classmethod
    def tearDownClass(cls):
        cls.run_.close()

    def test_it_loads_and_answers(self):
        self.assertIsNotNone(self.module, self.ctx.module_errors)
        status, _h, body = self.run_.get("/api/state")
        self.assertEqual(status, 200)
        data = envelope(body)["data"]
        self.assertEqual(data["app"]["modules"], {"shaders": "ok"})
        self.assertEqual(data["app"]["state_errors"], {})
        self.assertIsInstance(data["shaders"], dict)
        routes = self.run_.app.routes
        self.assertIn(("GET", "/api/shaders/gate"), routes)
        if ("GET", "/api/shaders/ping") in routes:      # the stub's; the backend proper may drop it
            status, _h, body = self.run_.get("/api/shaders/ping")
            self.assertEqual(status, 200)
            self.assertEqual(envelope(body)["data"]["module"], "shaders")
        status, _h, _b = self.run_.get("/api/shaders/nosuch")
        self.assertEqual(status, 404)

    def assert_gate(self, gate: dict) -> None:
        self.assertIsInstance(gate, dict)
        self.assertLessEqual(self.GATE_KEYS, set(gate), gate)
        for key in ("ready", "needed", "percent", "checked_unix"):
            self.assertIsNone(gate[key], f"{key}: no readiness check has run in this settings folder")
        self.assertIsInstance(gate["stale"], list)
        self.assertLessEqual(set(gate["stale"]), self.STALE_WORDS, gate["stale"])
        self.assertIsNone(gate["profile"])
        json.dumps(gate)

    def test_the_gate_has_its_shape_and_no_made_up_number(self):
        self.assert_gate(self.module.gate(self.ctx))
        status, _h, body = self.run_.get("/api/shaders/gate")
        self.assertEqual(status, 200)
        self.assert_gate(envelope(body)["data"])

    def test_control_checks_and_refuses_without_a_preparation(self):
        for request, jobs in (("pause", None), ("resume", None), ("cancel", None), ("jobs", 4)):
            with self.assertRaises(common.ApiError, msg=request) as refused:
                self.module.control(self.ctx, request, jobs)
            self.assertIn(refused.exception.status, (409, 503), request)
            self.assertRegex(refused.exception.message, "[A-Za-z]{3}", "the message is for the user")
        for request, jobs in (("nosuch", None), ("", None), ("jobs", 0), ("jobs", 15), ("jobs", None)):
            with self.assertRaises(common.ApiError, msg=f"{request} {jobs}") as refused:
                self.module.control(self.ctx, request, jobs)
            self.assertEqual(refused.exception.status, 400, f"{request} {jobs}")
        written = [name for _folder, _dirs, files in os.walk(self.run_.tmp) for name in files
                   if name == "warm-control.json"]
        self.assertEqual(written, [], "nothing runs, so nothing is asked of it")


@unittest.skipUnless(shutil.which("node"), "node is not installed")
class ScriptSyntaxTest(unittest.TestCase):
    """Every script of the page parses as an ES module (node --check; nothing is run)."""

    def test_every_script_parses(self):
        scripts = []
        for folder, _dirs, files in os.walk(os.path.join(WEB, "js")):
            scripts += [os.path.join(folder, name) for name in files if name.endswith(".js")]
        self.assertGreaterEqual(len(scripts), 15)
        for path in sorted(scripts):
            with open(path, "rb") as f:
                done = subprocess.run([shutil.which("node"), "--input-type=module", "--check"], stdin=f,
                                      capture_output=True, timeout=60, check=False)
            self.assertEqual(done.returncode, 0, f"{path}: {done.stderr.decode('utf-8', 'replace')}")


if __name__ == "__main__":
    unittest.main()
