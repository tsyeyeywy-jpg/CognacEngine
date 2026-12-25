#!/usr/bin/env python3
"""Cognac Launcher: the page and the small local server behind it.

    python -I launcher/cognac/server.py                      (Windows: CognacLauncher.bat)
    python -I launcher/cognac/server.py --no-run --no-window --port 8791     (look only: nothing is ever started)

    --port N            the port on 127.0.0.1 (default: any free one)
    --no-window         do not open the page; its address is printed
    --no-run            preview: PLAY and the tools answer with what they would run and start nothing
    --stay              keep serving after the window is closed
    --settings-dir DIR  another folder for the settings (launcher.json included): nothing of the user's is touched
    --runtime PATH      a runtime to remember and use (a Leonida package or checkout, a VIctory checkout, or a runtime
                        executable); --repo is the same. Without it the runtime chosen in Settings is used.
    --hardware-fixture NAME   only with --no-run: a made-up PC of tools/fixtures.py stands for this PC's hardware
                        (rtx3060, rtx4060, radeon, ...); the pages say that they show test data

Serves launcher/cognac/web on http://127.0.0.1:<port> (this machine only), opens it in a window of its own (Edge or
Chrome in app mode with a profile of its own, else the default browser) and answers the page through the backend
modules in launcher/cognac/backend, each loaded by path: one that does not load is named in /api/state and the
others go on. CONTRACT.md beside this file is the written contract.

Who may ask (the model of launcher/serve.py): only a page this server handed out. A request must name the loopback
address in Host, must not come from another site (Origin, Sec-Fetch-Site), carries the token written into the page for
this run as X-Cognac-Token on every /api request, and as a cookie for the event stream and /media. Paths never come
from the page; files are served from the web folder by a list of extensions, with no "..", no absolute path and
nothing decoded.

Standard library only. The internet is asked only by backend/updates.py (signed GitHub release manifests, while
automatic update checks are on) and by the Components page when the user installs a pinned file; no artwork, no accounts.
"""
from __future__ import annotations

import argparse
import hmac
import http.server
import importlib.util
import json
import os
import re
import secrets
import select
import shutil
import socket
import subprocess
import sys
import threading
import time
import traceback
import urllib.parse
import urllib.request
import webbrowser

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
WEB = os.path.join(HERE, "web")
BACKEND = os.path.join(HERE, "backend")
FONTS_DIR = os.path.join(REPO, "launcher", "native", "fonts")
# The four font files the page may ask for (launcher/native/fonts, SIL Open Font License), by their exact names.
FONTS = ("IBMPlexSans-Regular.ttf", "ChakraPetch-SemiBold.ttf", "ChakraPetch-Bold.ttf", "JetBrainsMono-Regular.ttf")
MAX_BODY = 64 * 1024
QUIET_SECONDS = 12.0        # with no page connected for this long, and nothing running, the server ends
NO_PAGE_SECONDS = 180.0     # a window that never showed up: the server does not stay behind for ever
KEEP_ALIVE = 10.0           # seconds between two comment lines of an idle event stream
CSP = ("default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; "
       "connect-src 'self'; frame-ancestors 'none'; base-uri 'none'")
# A picture drawn in SVG may style itself and nothing else: no script, nothing fetched (as launcher/serve.py's logo).
CSP_SVG = "default-src 'none'; style-src 'unsafe-inline'"
# What a module hands out under /media/: shown or saved, never run.
CSP_MEDIA = "default-src 'none'; style-src 'unsafe-inline'; sandbox"
STATIC_TYPES = {
    ".html": "text/html; charset=utf-8", ".css": "text/css; charset=utf-8", ".js": "text/javascript; charset=utf-8",
    ".json": "application/json; charset=utf-8", ".svg": "image/svg+xml", ".png": "image/png", ".jpg": "image/jpeg",
    ".jpeg": "image/jpeg", ".webp": "image/webp", ".ico": "image/x-icon", ".woff2": "font/woff2",
}
TOKEN_META = '<meta name="cognac-token" content="">'


def _load(name: str, path: str):
    """A module of this repository loaded by path (`python -I` leaves its folders off sys.path)."""
    module = sys.modules.get(name)
    if module is not None and os.path.normcase(getattr(module, "__file__", "") or "") == os.path.normcase(path):
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    try:
        spec.loader.exec_module(module)
    except BaseException:
        sys.modules.pop(name, None)
        raise
    return module


common = _load("cognac_common", os.path.join(BACKEND, "common.py"))
host_allowed = common.load_by_path("leonida_viewer_serve", os.path.join(REPO, "viewer", "serve.py")).host_allowed
ApiError = common.ApiError
Msg, tr, pl = common.Msg, common.tr, common.pl


# ---------------------------------------------------------------- who is asking, and for which file

def origin_allowed(origin: str | None, port: int) -> bool:
    """True when a request's Origin header is this server's own page: http, the loopback address, this port. A
    request without the header (a page's own GET, a local tool) is allowed; "null" and every other site are not."""
    if origin is None:
        return True
    scheme, sep, rest = origin.strip().partition("://")
    if not sep or scheme.lower() != "http" or not rest or "/" in rest or not host_allowed(rest):
        return False
    _name, colon, number = rest.rpartition(":")
    return (number if colon and number.isdigit() else "80") == str(port)


_STATIC_PATH = re.compile(r"(?:/[A-Za-z0-9_][A-Za-z0-9_.-]*)+")
_DEVICES = frozenset({"CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$",
                      *(f"COM{i}" for i in "123456789"), *(f"LPT{i}" for i in "123456789")})


def static_file(web_dir: str, request_path: str) -> tuple[str, str] | None:
    """(file, content type) of a request path under the web folder; None for anything that is not a plain file of a
    listed extension inside it. The path is matched as it came, undecoded: letters, digits, "_", "-" and "." in
    segments that do not start with a dot, so there is no "..", no drive, no backslash, no stream name, no percent."""
    if not isinstance(request_path, str) or len(request_path) > 300 or not _STATIC_PATH.fullmatch(request_path):
        return None
    parts = request_path[1:].split("/")
    for part in parts:
        if ".." in part or part.endswith(".") or part.split(".", 1)[0].upper() in _DEVICES:
            return None
    kind = STATIC_TYPES.get(os.path.splitext(parts[-1])[1].lower())
    if kind is None:
        return None
    root = os.path.realpath(web_dir)
    target = os.path.realpath(os.path.join(root, *parts))
    try:
        inside = os.path.normcase(os.path.commonpath([root, target])) == os.path.normcase(root)
    except ValueError:
        return None
    return (target, kind) if inside and os.path.isfile(target) else None


def parse_query(text: str) -> dict:
    """A query string as a dict of text (the last value of a name that comes twice)."""
    try:
        pairs = urllib.parse.parse_qsl(text, keep_blank_values=True, max_num_fields=64)
    except ValueError:
        raise ApiError(Msg('Request not parsed: too many parameters.')) from None
    return dict(pairs)


# ---------------------------------------------------------------- the application

class App:
    """The context, the backend modules, their routes and the token of this run."""

    def __init__(self, repo: str = REPO, settings_dir: str | None = None, can_run: bool = True,
                 backend_dir: str = BACKEND, web_dir: str = WEB, modules: tuple = common.MODULES,
                 token: str | None = None, runtime: str | None = None):
        self.ctx = common.Context(repo=repo, settings_dir=settings_dir, can_run=can_run)
        self.ctx.app_root = os.path.abspath(repo)
        self.ctx.runtime_argument = os.path.abspath(runtime) if runtime else None
        self.web_dir = web_dir
        self.backend_dir = backend_dir
        self.module_names = tuple(modules)
        self.token = token or secrets.token_urlsafe(24)
        self.port = 0
        self.closing = False
        self._stopped = False
        self._stop_lock = threading.Lock()
        self.started_at = time.time()
        self.routes: dict = {}
        self._commit: str | None = None
        self._commit_known = False
        self._commit_lock = threading.Lock()
        common.load_modules(self.ctx, self.module_names, backend_dir)
        self._own_routes()
        for name in self.module_names:
            self._module_routes(name)

    # ---- routes

    def _own_routes(self) -> None:
        self.routes[("GET", "/api/state")] = lambda _args: self.state()
        self.routes[("GET", "/api/jobs")] = lambda _args: {"jobs": self.ctx.jobs.list()}
        self.routes[("GET", "/api/log")] = lambda args: self.ctx.log_tail(
            common.arg_int(args, "limit", common.LOG_LINES, lo=0, hi=common.LOG_LINES))

    def _module_routes(self, name: str) -> None:
        module = self.ctx.modules.get(name)
        make = getattr(module, "routes", None) if module is not None else None
        if make is None:
            return
        try:
            routes = make(self.ctx)
            if not isinstance(routes, dict):
                raise TypeError("routes(ctx) must return a dict")
            checked = {}
            for key, handler in routes.items():
                method, path = key
                if method not in ("GET", "POST") or not callable(handler):
                    raise ValueError(f"not a route: {key!r}")
                if not re.fullmatch(rf"/(?:api|media)/{re.escape(name)}/[a-z0-9][a-z0-9_/-]*", path):
                    raise ValueError(f"{path}: a route of this module is /api/{name}/<action> or /media/{name}/<action>")
                if path.startswith("/media/") and method != "GET":
                    raise ValueError(f"{path}: /media/ routes are GET only")
                checked[(method, path)] = handler
        except Exception as err:   # another agent's module: its mistake is shown, the launcher goes on
            traceback.print_exc()
            self.ctx.module_errors[name] = f"routes: {type(err).__name__}: {err}"
            return
        self.routes.update(checked)

    # ---- the modules' threads

    def start(self) -> None:
        for name in self.module_names:
            module = self.ctx.modules.get(name)
            begin = getattr(module, "start", None) if module is not None else None
            if begin is None:
                continue
            try:
                begin(self.ctx)
            except Exception as err:
                traceback.print_exc()
                self.ctx.module_errors[name] = f"start: {type(err).__name__}: {err}"

    def stop(self, wait: float = 5.0) -> None:
        """Ends the launcher's own work: every job that runs is cancelled (its on_cancel ends the command it runs,
        with its children: a build, the DLSS download, a dry run) and given `wait` seconds to end, then each module's
        stop() in reverse order. A game started from here is never ended by this. Called once; later calls return."""
        with self._stop_lock:
            if self._stopped:
                return
            self._stopped = True
        self.closing = True
        running = [job for job in self.ctx.jobs.list() if job.get("state") == "running"]
        for job in running:
            try:
                self.ctx.jobs.cancel(job["id"])
            except Exception:
                traceback.print_exc()
        deadline = time.monotonic() + max(0.0, wait)
        for job in running:
            left = deadline - time.monotonic()
            if left <= 0:
                break
            self.ctx.jobs.wait(job["id"], left)
        for name in reversed(self.module_names):
            module = self.ctx.modules.get(name)
            end = getattr(module, "stop", None) if module is not None else None
            if end is None:
                continue
            try:
                end(self.ctx)
            except Exception:
                traceback.print_exc()

    # ---- what the page shows

    def repo_commit(self) -> str | None:
        """git rev-parse --short HEAD of the checkout, asked once; None where there is no git or no repository."""
        with self._commit_lock:
            if not self._commit_known:
                code, out = common.quiet_run(["git", "-C", self.ctx.repo, "rev-parse", "--short", "HEAD"], timeout=5.0)
                self._commit = out.strip() if code == 0 and re.fullmatch(r"[0-9a-f]{4,40}", out.strip()) else None
                self._commit_known = True
            return self._commit

    def state(self) -> dict:
        ctx = self.ctx
        modules, slices, state_errors = {}, {}, {}
        for name in self.module_names:
            module = ctx.modules.get(name)
            error = ctx.module_errors.get(name)
            modules[name] = "ok" if module is not None and error is None else "error: " + (error or "not loaded")
            slices[name] = {}
            report = getattr(module, "state", None) if module is not None else None
            if report is None:
                continue
            try:
                part = report(ctx)
                if not isinstance(part, dict):
                    raise TypeError("state(ctx) must return a dict")
                common.to_json(part)
                slices[name] = part
            except Exception as err:   # one module's state must not take the page's whole state with it
                traceback.print_exc()
                state_errors[name] = f"{type(err).__name__}: {err}"
        app = {"name": common.APP_NAME, "version": common.VERSION, "repo_commit": self.repo_commit(),
               "platform": "windows" if common.WINDOWS else "linux", "can_run": ctx.can_run,
               "isolated": ctx.isolated, "modules": modules, "state_errors": state_errors,
               "language": common.language(), "languages": list(common.LANGUAGES),
               "python": ".".join(str(part) for part in sys.version_info[:3]), "started": self.started_at}
        return {"app": app, **slices}

    def busy(self) -> bool:
        """Whether the game runs (as the runner says) or a job does: the server does not end then."""
        runner = self.ctx.module("runner")
        try:
            if runner is not None and runner.is_running():
                return True
        except Exception:
            traceback.print_exc()
        module = self.ctx.module("components")
        return self.ctx.jobs.running() or bool(module and getattr(module, "LOCK", None) and module.LOCK.locked())

    # ---- serving

    def serve(self, port: int = 0) -> "Server":
        """A server for this application on 127.0.0.1:<port> (0: any free one). OSError when the port is taken."""
        handler = type("CognacHandler", (Handler,), {"app": self})
        server = Server(("127.0.0.1", port), handler)
        self.port = server.server_address[1]
        return server

    @property
    def cookie_name(self) -> str:
        return f"cognac_{self.port}"    # cookies are not kept apart by port: two launchers must not swap theirs


class Handler(http.server.BaseHTTPRequestHandler):
    server_version = "CognacLauncher"
    sys_version = ""
    protocol_version = "HTTP/1.1"
    timeout = 120       # an idle kept-alive connection is closed; the event stream writes every few seconds
    app: App

    def log_message(self, *_args) -> None:     # the console stays for the launcher's own lines
        pass

    def handle(self) -> None:
        try:
            super().handle()
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError, TimeoutError):
            pass    # the page closed the connection

    # ---- who is asking

    def _local(self) -> bool:
        hosts = self.headers.get_all("Host", [])
        if len(hosts) > 1 or not host_allowed(hosts[0] if hosts else None):
            self._fail(403, Msg('Open the launcher at http://127.0.0.1 or http://localhost.'))
            return False
        if not origin_allowed(self.headers.get("Origin"), self.app.port) or \
                self.headers.get("Sec-Fetch-Site", "").strip().lower() == "cross-site":
            self._fail(403, Msg('The request came from another page and was rejected.'))
            return False
        return True

    def _has_token(self) -> bool:
        given = self.headers.get("X-Cognac-Token", "")
        return hmac.compare_digest(given.encode("utf-8", "replace"), self.app.token.encode("ascii"))

    def _has_cookie(self) -> bool:
        wanted = self.app.token.encode("ascii")
        for part in self.headers.get("Cookie", "").split(";"):
            name, _eq, value = part.strip().partition("=")
            if name == self.app.cookie_name and hmac.compare_digest(value.encode("utf-8", "replace"), wanted):
                return True
        return False

    # ---- answers

    def _head(self, code: int, kind: str, length: int | None, extra: dict | None = None) -> None:
        headers = {"Content-Type": kind, "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff",
                   "Referrer-Policy": "no-referrer", "Cross-Origin-Resource-Policy": "same-origin",
                   "Content-Security-Policy": CSP}
        if length is not None:
            headers["Content-Length"] = str(length)
        if self.command == "POST" and not getattr(self, "_body_read", False):
            headers["Connection"] = "close"     # a body nobody read must not be taken for the next request
            self.close_connection = True
        headers.update(extra or {})
        self.send_response(code)
        for name, value in headers.items():
            self.send_header(name, value)
        self.end_headers()

    def _json(self, code: int, payload: dict) -> None:
        body = common.to_json(common.localize(payload)).encode("utf-8")
        self._head(code, "application/json; charset=utf-8", len(body))
        self.wfile.write(body)

    def _fail(self, code: int, message: str, details: dict | None = None) -> None:
        payload = {"ok": False, "message": message}
        if details:
            payload["details"] = details
        self._json(code, payload)

    def _page(self) -> None:
        try:
            with open(os.path.join(self.app.web_dir, "index.html"), encoding="utf-8") as f:
                text = f.read()
        except OSError as err:
            self._fail(500, tr('No page file index.html: {0}', (err.strerror or err)))
            return
        token = self.app.token
        body = text.replace(TOKEN_META, f'<meta name="cognac-token" content="{token}">', 1).encode("utf-8")
        self._head(200, "text/html; charset=utf-8", len(body), {
            "Set-Cookie": f"{self.app.cookie_name}={token}; HttpOnly; SameSite=Strict; Path=/",
            "Cross-Origin-Opener-Policy": "same-origin"})
        self.wfile.write(body)

    def _file(self, path: str, kind: str, extra: dict | None = None) -> None:
        try:
            f = open(path, "rb")
            size = os.fstat(f.fileno()).st_size
        except OSError:
            self._fail(404, Msg('No such file.'))
            return
        with f:
            self._head(200, kind, size, extra)
            left = size
            while left > 0:
                try:
                    block = f.read(min(left, 256 * 1024))
                except OSError:
                    block = b""
                if not block:
                    self.close_connection = True    # the file shrank under us: the length promised is not met
                    return
                self.wfile.write(block)
                left -= len(block)

    def _static(self, path: str) -> None:
        found = static_file(self.app.web_dir, path)
        if found is None:
            self._fail(404, Msg('No such file.'))
            return
        file, kind = found
        self._file(file, kind, {"Content-Security-Policy": CSP_SVG} if kind == "image/svg+xml" else None)

    def _font(self, name: str) -> None:
        if name not in FONTS:
            self._fail(404, Msg('No such font.'))
            return
        self._file(os.path.join(FONTS_DIR, name), "font/ttf")

    def _binary(self, answer) -> None:
        extra = {"Content-Security-Policy": CSP_MEDIA}
        if answer.download_name:
            name = urllib.parse.quote(str(answer.download_name), safe="")
            extra["Content-Disposition"] = f"attachment; filename*=UTF-8''{name}"
        kind = str(answer.content_type or "application/octet-stream")
        if isinstance(answer, common.File):
            self._file(answer.path, kind, extra)
            return
        self._head(200, kind, len(answer.data), extra)
        self.wfile.write(answer.data)

    def _events(self) -> None:
        """Server-sent events: everything the bus is given, each as one "data:" line of {"topic", "data", "seq"}."""
        bus = self.app.ctx.bus
        listener = bus.subscribe()
        try:
            self._head(200, "text/event-stream; charset=utf-8", None, {"Connection": "close"})
            self.close_connection = True
            self._emit(common.to_json({"topic": "hello", "seq": bus.seq,
                                       "data": {"version": common.VERSION, "started": self.app.started_at}}))
            written = time.monotonic()
            while not self.app.closing:
                event = listener.get(timeout=1.0)
                if event is None:
                    if self._gone():
                        break
                    if time.monotonic() - written >= KEEP_ALIVE:
                        self.wfile.write(b": keep-alive\n\n")
                        self.wfile.flush()
                        written = time.monotonic()
                    continue
                lost = listener.take_lost()
                if lost:    # the page was not reading: it asks for the whole state again
                    self._emit(common.to_json({"topic": "lost", "seq": event[0], "data": {"events": lost}}))
                self._emit(event[2])
                written = time.monotonic()
        except (OSError, ValueError):
            pass    # the page went away
        finally:
            bus.unsubscribe(listener)

    def _emit(self, text: str) -> None:
        self.wfile.write(b"data: " + text.encode("utf-8") + b"\n\n")
        self.wfile.flush()

    def _gone(self) -> bool:
        """Whether the page closed its end of the stream (seen at once, not at the next write)."""
        try:
            readable, _w, _x = select.select([self.connection], [], [], 0)
            return bool(readable) and self.connection.recv(1, socket.MSG_PEEK) == b""
        except (OSError, ValueError):
            return True

    # ---- /api and /media

    def _call(self, method: str, path: str, args: dict, media: bool) -> None:
        app = self.app
        jobs = re.fullmatch(r"/api/jobs/(j[0-9a-f]{1,32})(/cancel)?", path)
        try:
            if jobs and (method == "POST") == bool(jobs.group(2)):
                job = app.ctx.jobs.cancel(jobs.group(1)) if jobs.group(2) else app.ctx.jobs.get(jobs.group(1))
                if job is None:
                    raise ApiError(Msg('No such job: it ended long ago or the launcher was restarted.'), 404)
                result = job
            else:
                handler = app.routes.get((method, path))
                if handler is None:
                    self._no_route(method, path)
                    return
                result = handler(args)
        except ApiError as err:
            self._fail(err.status, err.message, err.details)
            return
        except Exception as err:   # a handler's own mistake: said to the page, and the server goes on
            traceback.print_exc()
            self._fail(500, tr('Internal launcher error: {0}: {1}', (type(err).__name__), (err)))
            return
        if isinstance(result, (common.File, common.Bytes)):
            if media:
                self._binary(result)
            else:
                self._fail(500, Msg('Internal launcher error: a file is served only at /media/.'))
            return
        if result is None:
            result = {}
        if media or not isinstance(result, dict):
            self._fail(500, Msg('Internal launcher error: the handler returned something it should not.'))
            return
        try:
            body = common.to_json(common.localize({"ok": True, "data": result})).encode("utf-8")
        except (TypeError, ValueError) as err:
            traceback.print_exc()
            self._fail(500, tr('Internal launcher error: the answer cannot be written as JSON ({0}).', (err)))
            return
        self._head(200, "application/json; charset=utf-8", len(body))
        self.wfile.write(body)

    def _no_route(self, method: str, path: str) -> None:
        app = self.app
        if any(route_path == path for _method, route_path in app.routes) or \
                (method == "GET" and re.fullmatch(r"/api/jobs/j[0-9a-f]{1,32}/cancel", path)):
            self._fail(405, Msg('This request uses a different method.'))
            return
        parts = path.split("/")
        name = parts[2] if len(parts) > 2 else ""
        if name in app.module_names and name not in app.ctx.modules:
            reason = app.ctx.module_errors.get(name, "not loaded")
            self._fail(503, tr('Launcher part "{0}" did not load: {1}', (name), (reason)))
            return
        self._fail(404, Msg('No such request.'))

    # ---- requests

    def do_GET(self) -> None:
        if not self._local():
            return
        path, _mark, query = self.path.partition("?")
        if path in ("/", "/index.html"):
            self._page()
        elif path == "/hello":      # what a second start asks, to find a launcher that already runs
            self._json(200, {"ok": True, "data": {"app": "cognac-launcher", "version": common.VERSION}})
        elif path == "/api/events":
            if self._has_cookie():
                self._events()
            else:
                self._fail(403, Msg('Reload the launcher page.'))
        elif path.startswith("/api/") or path.startswith("/media/"):
            media = path.startswith("/media/")
            if not (self._has_cookie() if media else self._has_token()):
                self._fail(403, Msg('Reload the launcher page.'))
                return
            try:
                args = parse_query(query)
            except ApiError as err:
                self._fail(err.status, err.message)
                return
            self._call("GET", path, args, media)
        elif path.startswith("/fonts/"):
            self._font(path[len("/fonts/"):])
        else:
            self._static(path)

    def do_POST(self) -> None:
        self._body_read = False     # (one handler serves every request of a kept-alive connection)
        if not self._local():
            return
        path = self.path.partition("?")[0]
        if not path.startswith("/api/"):
            self._fail(404, Msg('No such request.'))
            return
        if not self._has_token():
            self._fail(403, Msg('Reload the launcher page.'))
            return
        text = self.headers.get("Content-Length", "").strip()
        if not (text.isascii() and text.isdigit() and len(text) <= 12):
            self._fail(411, Msg('Request not accepted: it has no length.'))
            return
        length = int(text)
        if length > MAX_BODY:
            self._fail(413, tr('Request not accepted: it is larger than {0} KiB.', (MAX_BODY // 1024)))
            return
        raw = self.rfile.read(length)
        self._body_read = True
        try:
            body = json.loads(raw.decode("utf-8")) if raw.strip() else {}
            if not isinstance(body, dict):
                raise ValueError
        except (ValueError, UnicodeDecodeError):
            self._fail(400, Msg('Request not parsed: a JSON object was expected.'))
            return
        if getattr(self.app.ctx, "update_pending", False):
            self._fail(409, "Обновление лаунчера уже запущено.")
            return
        self._call("POST", path, body, False)


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True
    # Off: on Windows SO_REUSEADDR lets a second server bind a port that is being listened on, and the page of one
    # launcher would then talk to the other (viewer/serve.py has the story).
    allow_reuse_address = False
    request_queue_size = 64


# ---------------------------------------------------------------- the window

def browsers() -> list[str]:
    """Chromium browsers that can show a page as a window of its own (--app), Edge first."""
    found = []
    if common.WINDOWS:
        bases = [os.environ.get(name) for name in ("ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA")]
        for sub in (("Microsoft", "Edge", "Application", "msedge.exe"), ("Google", "Chrome", "Application", "chrome.exe")):
            found += [os.path.join(base, *sub) for base in bases if base]
    found += [shutil.which(name) for name in ("msedge", "chrome", "chromium", "chromium-browser", "google-chrome",
                                               "microsoft-edge", "brave")]
    seen, kept = set(), []
    for exe in found:
        if exe and os.path.isfile(exe) and os.path.normcase(exe) not in seen:
            seen.add(os.path.normcase(exe))
            kept.append(exe)
    return kept


def window_command(exe: str, url: str, profile: str) -> list[str]:
    """The command that shows `url` as an application window with a browser profile of its own: no extensions, its
    own window placement, and the browser's own background traffic (updates, sync, reports) asked to stay off."""
    return [exe, f"--app={url}", "--window-size=1140,754", f"--user-data-dir={profile}", "--no-first-run",
            "--no-default-browser-check", "--disable-sync", "--disable-background-networking",
            "--disable-component-update", "--disable-default-apps", "--disable-domain-reliability", "--no-pings",
            "--hide-crash-restore-bubble"]


def open_window(url: str, profile: str) -> str:
    """Opens the page in a window of its own, else in the default browser. Returns what was used."""
    for exe in browsers():
        try:
            subprocess.Popen(window_command(exe, url, profile), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL)
            return exe
        except OSError:
            continue
    webbrowser.open(url)
    return "the default browser"


def webview_dir(core) -> str:
    path = os.path.join(core.local_data_dir(), "Leonida", "cognac-webview")
    former = os.path.join(core.local_data_dir(), "Leonida", "victora-webview")
    if not os.path.exists(path) and os.path.isdir(former):
        try:
            os.rename(former, path)     # the window's profile of the launcher's former name: its size and place
        except OSError:
            pass
    return path


# ---------------------------------------------------------------- one launcher at a time

def instance_path(core) -> str:
    return os.path.join(core.local_data_dir(), "Leonida", "cognac-launcher.json")


def running_instance(core) -> str | None:
    """The address of a launcher that already runs for this user (it wrote its port down and answers /hello); None
    when there is none. Only this machine is asked."""
    data = common.read_json_file(instance_path(core), {})
    port, pid = data.get("port"), data.get("pid")
    if not isinstance(port, int) or not isinstance(pid, int) or not 0 < port < 65536 or pid == os.getpid():
        return None
    if not common.process_alive(pid):
        return None
    url = f"http://127.0.0.1:{port}/"
    try:
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))    # loopback, never through a proxy
        with opener.open(url + "hello", timeout=2.0) as response:
            answer = json.loads(response.read(4096).decode("utf-8"))
    except (OSError, ValueError):
        return None
    return url if isinstance(answer, dict) and (answer.get("data") or {}).get("app") == "cognac-launcher" else None


def note_instance(core, port: int) -> None:
    try:
        common.write_json_file(instance_path(core), {"pid": os.getpid(), "port": port, "started": time.time()})
    except OSError:
        pass


def forget_instance(core) -> None:
    data = common.read_json_file(instance_path(core), {})
    if data.get("pid") == os.getpid():
        try:
            os.remove(instance_path(core))
        except OSError:
            pass


# ---------------------------------------------------------------- starting

def port_number(text: str) -> int:
    if not (text.isascii() and text.isdigit()) or not 0 <= int(text) <= 65535:
        raise argparse.ArgumentTypeError("a port is 0 to 65535")
    return int(text)


_no_console = False     # started by pythonw.exe (a shortcut may do it): no console, so its lines go to a log file


def _log_to_file(folder: str) -> None:
    """Without a console the launcher's own lines and tracebacks go to a file in the logs folder."""
    try:
        os.makedirs(folder, exist_ok=True)
        path = os.path.join(folder, "cognac-launcher.log")
        if os.path.isfile(path) and os.path.getsize(path) > 1024 * 1024:
            os.replace(path, path + ".old")
        stream = open(path, "a", encoding="utf-8", newline="\n", buffering=1)
    except OSError:
        stream = open(os.devnull, "w", encoding="utf-8", newline="\n")
    sys.stdout = sys.stderr = stream
    print(f"--- {time.strftime('%Y-%m-%d %H:%M:%S')} {common.APP_NAME} {common.VERSION}", flush=True)


_console_handlers: list = []    # the ctypes callbacks of watch_console (kept: Windows calls them later)

CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT = 1, 2, 5, 6


def watch_console(end_now: threading.Event, shutdown) -> bool:
    """Hears the console's own ends (SetConsoleCtrlHandler): Ctrl+Break asks the main loop to end as Ctrl+C does;
    closing the console window (CognacLauncher.bat's), signing out or shutting down runs `shutdown()` at once, on
    the handler's own thread, because Windows ends the process as soon as the handler returns (and within about five
    seconds in any case); Python's own signal handling would never get to run it. Ctrl+C stays Python's
    (KeyboardInterrupt). False where there is no console to watch (pythonw, not Windows)."""
    if not common.WINDOWS:
        return False
    try:
        import ctypes
        from ctypes import wintypes
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        handler_type = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.DWORD)
        kernel32.SetConsoleCtrlHandler.argtypes = [handler_type, wintypes.BOOL]
        kernel32.SetConsoleCtrlHandler.restype = wintypes.BOOL
    except (OSError, AttributeError):
        return False

    def on_event(kind):
        if kind == CTRL_BREAK_EVENT:
            end_now.set()
            return True
        if kind in (CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT):
            end_now.set()
            try:
                shutdown()
            except Exception:
                traceback.print_exc()
            return True
        return False        # Ctrl+C: Python's KeyboardInterrupt

    callback = handler_type(on_event)
    if not kernel32.SetConsoleCtrlHandler(callback, True):
        return False
    _console_handlers.append(callback)
    return True


def report_update_health(app) -> None:
    """After an update (backend/update_worker.py sets COGNAC_UPDATE_HEALTH): says this launcher started, with the
    modules that did not load, in the file the updater waits for. The updater puts the previous launcher back when
    the file does not come or names a module that failed."""
    path = os.environ.pop("COGNAC_UPDATE_HEALTH", "")
    if not path:
        return
    root = os.path.normcase(os.path.abspath(getattr(app.ctx, "app_root", None) or app.ctx.repo))
    target = os.path.abspath(path)
    name = os.path.basename(target)
    if os.path.normcase(os.path.dirname(target)) != root or not re.fullmatch(r"\.ve-update-health-[0-9a-f]{16}\.json", name):
        return
    failed = sorted(k for k, v in app.ctx.module_errors.items() if not str(v).startswith(("start:", "routes:")))
    try:
        tmp = target + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump({"version": common.VERSION, "pid": os.getpid(), "module_errors": failed}, f)
        os.replace(tmp, target)
    except OSError:
        traceback.print_exc()


def _say_fatal(text: str) -> None:
    """Why the launcher did not start: on the console, or, without one, in a message box."""
    print(f"cognac: {text}", file=sys.stderr, flush=True)
    if _no_console and common.WINDOWS:
        try:
            import ctypes
            ctypes.windll.user32.MessageBoxW(None, text, common.APP_NAME, 0x10)
        except Exception:
            pass


def hardware_fixture(name: str, preview: bool) -> dict:
    """A made-up PC for a preview (tools/fixtures.py, test data): only with --no-run, so that a launcher that can
    start the game never shows hardware that is not this PC's."""
    if not preview:
        raise ValueError("--hardware-fixture is for a preview: give --no-run with it")
    fixtures = common.load_by_path("cognac_fixtures", os.path.join(HERE, "tools", "fixtures.py"))
    if name not in fixtures.FIXTURES:
        raise ValueError(f"no made-up PC named {name}: one of {', '.join(sorted(fixtures.FIXTURES))}")
    return fixtures.fixture(name)


def main(argv: list[str] | None = None) -> int:
    global _no_console
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--port", type=port_number, default=0, help="the port on 127.0.0.1 (default: any free one)")
    ap.add_argument("--no-window", action="store_true", help="do not open the page; the address is printed")
    ap.add_argument("--no-run", action="store_true",
                    help="preview: PLAY and the tools answer with what they would run and start nothing")
    ap.add_argument("--stay", action="store_true", help="keep serving after the window is closed")
    ap.add_argument("--settings-dir", help="another folder for the settings: nothing of the user's is touched")
    ap.add_argument("--runtime", "--repo", dest="runtime", default=None,
                    help="a runtime to remember and use: a Leonida package or checkout, a VIctory checkout, or a "
                         "runtime executable (default: the one chosen in Settings)")
    ap.add_argument("--hardware-fixture", default=None, metavar="NAME",
                    help="preview only (with --no-run): show a made-up PC of launcher/cognac/tools/fixtures.py "
                         "(rtx3060, rtx4060, ...) in place of this one; the pages say that it is test data")
    if sys.stderr is None or sys.stdout is None:
        _no_console = True
        local = os.environ.get("LOCALAPPDATA") or os.path.join(os.path.expanduser("~"), ".local", "share")
        _log_to_file(os.path.join(local, "Leonida", "logs"))
    else:
        for stream in (sys.stdout, sys.stderr):
            try:    # a redirected stream is a strict code page under -I: "?" for what it cannot write
                stream.reconfigure(errors="replace")
            except (AttributeError, ValueError, OSError):
                pass
    args = ap.parse_args(argv)
    try:
        core = common.load_core()
    except Exception as err:
        traceback.print_exc()
        _say_fatal(tr('The launcher did not start: tools/leonida_launcher.py did not load ({0}: {1}).', (type(err).__name__), (err)))
        return 1

    # The user's own launcher (a window, the usual settings, any port) runs once: a second start shows the first.
    single = not args.no_window and not args.settings_dir and args.port == 0 and not args.no_run
    if single:
        url = running_instance(core)
        if url:
            print(f"cognac: already running at {url}; opening its window", flush=True)
            open_window(url, webview_dir(core))
            return 0

    try:
        app = App(settings_dir=args.settings_dir, can_run=not args.no_run, runtime=args.runtime)
        if args.hardware_fixture:
            app.ctx.hardware_fixture = hardware_fixture(args.hardware_fixture, args.no_run)
        server = app.serve(args.port)
    except OSError as err:
        _say_fatal(tr('Port {0} on 127.0.0.1 is busy ({1}). Run without --port: the launcher will take a free one.', (args.port), (err.strerror or err)))
        return 1
    except Exception as err:
        traceback.print_exc()
        _say_fatal(tr('The launcher did not start: {0}: {1}', (type(err).__name__), (err)))
        return 1
    url = f"http://127.0.0.1:{app.port}/"
    print(f"cognac: {url}" + ("  (preview: nothing is started)" if args.no_run else ""), flush=True)
    for name, error in app.ctx.module_errors.items():
        print(f"cognac: backend module {name} did not load: {error}", flush=True)
    threading.Thread(target=server.serve_forever, name="cognac-http", daemon=True).start()
    app.start()
    report_update_health(app)
    if single:
        note_instance(core, app.port)

    end_now = threading.Event()
    app.ctx.update_exit = end_now

    def shutdown() -> None:
        """The launcher's own end (once): its note of itself forgotten, its jobs cancelled with their commands, the
        modules stopped (the nvidia-smi child with them). A game started from it goes on."""
        if single:
            forget_instance(core)
        app.stop()

    watch_console(end_now, shutdown)
    if not args.no_window:
        used = open_window(url, webview_dir(core))
        print(f"cognac: the window is {used}; this console may be minimised and closes by itself", flush=True)
    bus = app.ctx.bus
    began = time.monotonic()
    try:
        while not end_now.wait(1.0):
            if args.stay or args.no_window:
                continue
            if bus.count() or app.busy():
                continue        # a page is open, or the game or a job runs: a game started here is never ended
            if bus.ever() and bus.idle_seconds() > QUIET_SECONDS:
                break           # the window was closed
            if not bus.ever() and time.monotonic() - began > NO_PAGE_SECONDS:
                break           # no window ever came
    except KeyboardInterrupt:
        pass
    shutdown()
    server.shutdown()
    server.server_close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
