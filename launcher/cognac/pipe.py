#!/usr/bin/env python3
"""Cognac Launcher: the backend behind the native window, talking over two pipes instead of a port.

    python -I launcher/cognac/pipe.py [--no-run] [--settings-dir DIR] [--runtime PATH]

Started by CognacLauncher.exe (launcher/native/host) with its standard input and output as the two ends of the
channel. Nothing listens on the network: no socket is opened, no port on 127.0.0.1, no browser is started. The
window's page asks for the same things as before (the page itself, its files, /api, /media); the window hands each
request over the pipe and gets the answer back, and the event stream of the page arrives as frames of its own.

The answers are made by the very code that serves the page over HTTP (server.Handler), so the routes, the envelope,
the limits and the headers are the same in both ways of running. What differs is who may ask: over HTTP a request
proves itself with the token of the run; here the only one that can write to the pipe is the process that started
this one, so the bridge states the token itself and checks what it is given instead:

    method       GET or POST
    path         "/" and printable ASCII without spaces, at most 4096 bytes; /api/events is not asked this way
    body         at most 64 KiB (the server's own limit), only with POST

Frames (a header line in ASCII ending in \\n, then the bytes it counts):

    window -> backend   REQ <id> <method> <path bytes> <body bytes>\\n<path><body>
                        QRY busy\\n                      is the game or a job running?
                        (end of input)                   the window is gone: stop
    backend -> window   CTL ready\\n                     the backend is up
                        RES <id> <status> <head bytes> <body bytes>\\n<head><body>     head: "Name: value\\r\\n" lines
                        EVT <bytes>\\n<json>             one event of the page's stream: {"topic", "data", "seq"}
                        CTL busy <0|1>\\n                the answer to QRY busy
                        CTL exit\\n                      the launcher must end now (an update is being installed)

Everything this process prints goes to its standard error, which the window writes to logs\\launcher-start.log.
Standard library only.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import importlib.util
import io
import os
import re
import sys
import threading
import traceback

HERE = os.path.dirname(os.path.abspath(__file__))
MAX_PATH_BYTES = 4096
MAX_HEADER_LINE = 256
WORKERS = 8
# Printable ASCII without the space: nothing that could end the request line or start a header of its own.
_PATH = re.compile(rb"/[\x21-\x7e]*")
_METHODS = (b"GET", b"POST")
# Headers of the answer the window has no use for: the connection's own, and the cookie that proves a browser page.
_DROPPED = {"connection", "date", "server", "set-cookie", "content-length", "keep-alive", "transfer-encoding"}


def load_server():
    """launcher/cognac/server.py as a module (`python -I` leaves this folder off sys.path)."""
    name = "cognac_server"
    module = sys.modules.get(name)
    if module is not None:
        return module
    spec = importlib.util.spec_from_file_location(name, os.path.join(HERE, "server.py"))
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    try:
        spec.loader.exec_module(module)
    except BaseException:
        sys.modules.pop(name, None)
        raise
    return module


class _Connection:
    """What http.server takes for a socket: the request to read and the answer it writes, both in memory."""

    def __init__(self, request: bytes):
        self._request = io.BytesIO(request)
        self.answer = bytearray()

    def makefile(self, *_args, **_kwargs):
        return self._request

    def sendall(self, data) -> None:
        self.answer += data

    def settimeout(self, _seconds) -> None:
        pass

    def setsockopt(self, *_args) -> None:
        pass


def check_request(method: bytes, path: bytes, body: bytes, max_body: int) -> tuple[int, str] | None:
    """None when the request may be handed to the server, else (status, reason)."""
    if method not in _METHODS:
        return 405, "only GET and POST"
    if len(path) > MAX_PATH_BYTES or not _PATH.fullmatch(path):
        return 400, "not a path"
    if path.partition(b"?")[0] == b"/api/events":
        return 404, "events come as frames"
    if method == b"GET" and body:
        return 400, "a GET has no body"
    if len(body) > max_body:
        return 413, "the body is too large"
    return None


class Bridge:
    """Answers the frames of `reader` on `writer` with the application `app` (a server.App)."""

    def __init__(self, server, app, reader, writer):
        self.server = server
        self.app = app
        self.reader = reader
        self.writer = writer
        self.handler = type("CognacPipeHandler", (server.Handler,), {"app": app})
        self._write_lock = threading.Lock()
        self._pool = concurrent.futures.ThreadPoolExecutor(max_workers=WORKERS, thread_name_prefix="cognac-pipe")
        self._closing = threading.Event()

    # ---- frames out

    def _send(self, header: str, *parts: bytes) -> None:
        with self._write_lock:
            try:
                self.writer.write(header.encode("ascii") + b"\n")
                for part in parts:
                    if part:
                        self.writer.write(part)
                self.writer.flush()
            except (OSError, ValueError):
                self._closing.set()     # the window went away

    def _refuse(self, request_id: int, status: int, reason: str) -> None:
        body = self.server.common.to_json({"ok": False, "message": reason}).encode("utf-8")
        head = b"Content-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\n"
        self._send(f"RES {request_id} {status} {len(head)} {len(body)}", head, body)

    # ---- one request

    def exchange(self, method: bytes, path: bytes, body: bytes) -> tuple[int, bytes, bytes]:
        """(status, head, body) of the server's answer to this request."""
        app = self.app
        lines = [method + b" " + path + b" HTTP/1.1", b"Host: 127.0.0.1",
                 b"X-Cognac-Token: " + app.token.encode("ascii"),
                 f"Cookie: {app.cookie_name}={app.token}".encode("ascii"), b"Connection: close"]
        if method == b"POST":
            lines += [b"Content-Type: application/json", b"Content-Length: " + str(len(body)).encode("ascii")]
        connection = _Connection(b"\r\n".join(lines) + b"\r\n\r\n" + body)
        self.handler(connection, ("127.0.0.1", 0), None)
        raw = bytes(connection.answer)
        top, _sep, payload = raw.partition(b"\r\n\r\n")
        first, _nl, rest = top.partition(b"\r\n")
        words = first.split(b" ", 2)
        if len(words) < 2 or not words[1].isdigit():
            raise ValueError("the server wrote no status line")
        kept = []
        for line in rest.split(b"\r\n"):
            name, colon, _value = line.partition(b":")
            if colon and name.decode("latin-1").strip().lower() not in _DROPPED:
                kept.append(line)
        head = b"".join(line + b"\r\n" for line in kept)
        return int(words[1]), head, payload

    def _answer(self, request_id: int, method: bytes, path: bytes, body: bytes) -> None:
        refused = check_request(method, path, body, self.server.MAX_BODY)
        if refused:
            self._refuse(request_id, *refused)
            return
        try:
            status, head, payload = self.exchange(method, path, body)
        except Exception as err:        # the bridge's own mistake: said to the page, and it goes on
            traceback.print_exc()
            self._refuse(request_id, 500, f"Internal launcher error: {type(err).__name__}: {err}")
            return
        self._send(f"RES {request_id} {status} {len(head)} {len(payload)}", head, payload)

    # ---- the page's event stream

    def _events(self) -> None:
        common = self.server.common
        bus = self.app.ctx.bus
        listener = bus.subscribe()
        try:
            hello = common.to_json({"topic": "hello", "seq": bus.seq,
                                    "data": {"version": common.VERSION, "started": self.app.started_at}})
            self._send(f"EVT {len(hello.encode('utf-8'))}", hello.encode("utf-8"))
            while not self._closing.is_set() and not self.app.closing:
                event = listener.get(timeout=1.0)
                if event is None:
                    continue
                lost = listener.take_lost()
                if lost:
                    text = common.to_json({"topic": "lost", "seq": event[0], "data": {"events": lost}}).encode("utf-8")
                    self._send(f"EVT {len(text)}", text)
                text = event[2].encode("utf-8")
                self._send(f"EVT {len(text)}", text)
        finally:
            bus.unsubscribe(listener)

    def _watch_exit(self, exit_event: threading.Event) -> None:
        while not self._closing.is_set():
            if exit_event.wait(0.5):
                self._send("CTL exit")
                return

    # ---- frames in

    def _read_exact(self, count: int) -> bytes | None:
        chunks = []
        left = count
        while left > 0:
            chunk = self.reader.read(left)
            if not chunk:
                return None
            chunks.append(chunk)
            left -= len(chunk)
        return b"".join(chunks)

    def run(self, exit_event: threading.Event | None = None) -> None:
        """Serves until the window closes its end. Returns then; the caller stops the application."""
        threading.Thread(target=self._events, name="cognac-pipe-events", daemon=True).start()
        if exit_event is not None:
            threading.Thread(target=self._watch_exit, args=(exit_event,), name="cognac-pipe-exit", daemon=True).start()
        self._send("CTL ready")
        try:
            while not self._closing.is_set():
                line = self.reader.readline(MAX_HEADER_LINE + 1)
                if not line:
                    break                                   # the window is gone
                if len(line) > MAX_HEADER_LINE or not line.endswith(b"\n"):
                    print("cognac: pipe: a frame header is too long or cut off; stopping", file=sys.stderr, flush=True)
                    break
                words = line.split()
                if words == [b"CTL", b"mounted"]:
                    self.server.report_update_health(self.app)
                    continue
                if words == [b"QRY", b"busy"]:
                    self._send(f"CTL busy {1 if self.app.busy() else 0}")
                    continue
                if len(words) != 5 or words[0] != b"REQ" or not all(word.isdigit() for word in (words[1], *words[3:])):
                    print(f"cognac: pipe: not a frame: {line[:80]!r}; stopping", file=sys.stderr, flush=True)
                    break
                request_id, path_size, body_size = int(words[1]), int(words[3]), int(words[4])
                if path_size > MAX_PATH_BYTES or body_size > self.server.MAX_BODY:
                    # Never read what is not going to be answered: the stream would no longer be in step.
                    skipped = self._read_exact(path_size + body_size) if path_size + body_size <= 1 << 26 else None
                    if skipped is None:
                        break
                    self._refuse(request_id, 413 if body_size > self.server.MAX_BODY else 400, "the request is too large")
                    continue
                path = self._read_exact(path_size)
                body = self._read_exact(body_size) if path is not None else None
                if path is None or body is None:
                    break
                self._pool.submit(self._answer, request_id, words[2], path, body)
        finally:
            self._closing.set()
            self._pool.shutdown(wait=False, cancel_futures=True)


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--no-run", action="store_true",
                    help="preview: PLAY and the tools answer with what they would run and start nothing")
    ap.add_argument("--settings-dir", help="another folder for the settings: nothing of the user's is touched")
    ap.add_argument("--runtime", "--repo", dest="runtime", default=None, help="a runtime to remember and use")
    args = ap.parse_args(argv)

    # The channel is this process's own standard output. Keep it for the frames alone: whatever a module prints
    # must not land between two frames, so everything else is sent to standard error from here on.
    writer = os.fdopen(os.dup(sys.stdout.fileno()), "wb")
    reader = os.fdopen(os.dup(sys.stdin.fileno()), "rb")
    os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
    sys.stdout = sys.stderr
    try:
        sys.stderr.reconfigure(errors="replace")
    except (AttributeError, ValueError, OSError):
        pass

    try:
        server = load_server()
        app = server.App(settings_dir=args.settings_dir, can_run=not args.no_run, runtime=args.runtime)
    except Exception as err:
        traceback.print_exc()
        print(f"cognac: the launcher did not start: {type(err).__name__}: {err}", file=sys.stderr, flush=True)
        return 1
    print("cognac: backend ready on the window's pipe (no port)" + ("  (preview: nothing is started)" if args.no_run else ""),
          file=sys.stderr, flush=True)
    for name, error in app.ctx.module_errors.items():
        print(f"cognac: backend module {name} did not load: {error}", file=sys.stderr, flush=True)
    app.start()
    try:
        if "COGNAC_DESKTOP_LANGUAGE" not in os.environ:
            server.report_update_health(app)
    except Exception:
        traceback.print_exc()
    exit_event = threading.Event()
    app.ctx.update_exit = exit_event
    desktop_pid = os.environ.pop("COGNAC_DESKTOP_PID", "")
    if desktop_pid.isdecimal():
        app.ctx.desktop_pid = int(desktop_pid)
    bridge = Bridge(server, app, reader, writer)
    try:
        bridge.run(exit_event)
    except KeyboardInterrupt:
        pass
    app.stop()
    return 0


if __name__ == "__main__":
    sys.exit(main())
