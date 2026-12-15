#!/usr/bin/env python3
"""The Cognac Launcher's backend over pipes (launcher/cognac/pipe.py): the channel of the native window.

    python -I tests/test_cognac_pipe.py

No port, no game, no network: a settings folder of its own in the temp folder and can_run False. The first group
drives the bridge inside this process over two OS pipes; the last one starts pipe.py as the window does and checks
that it answers, keeps its standard output for frames alone and ends when its input is closed.

Covered: the page, a file of it and /api answer without the window knowing the token; the answers are the HTTP
server's own (same envelope, same headers, no cookie); what is refused (another method, a path with a space or a
line break, the event stream as a request, a body over the limit) and that the stream stays in step after a refusal;
events arrive as frames; QRY busy; and that nothing binds a socket.
"""
from __future__ import annotations

import importlib.util
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PIPE = os.path.join(REPO, "launcher", "cognac", "pipe.py")


def load_pipe():
    spec = importlib.util.spec_from_file_location("cognac_pipe", PIPE)
    module = importlib.util.module_from_spec(spec)
    sys.modules["cognac_pipe"] = module
    spec.loader.exec_module(module)
    return module


pipe = load_pipe()


class Channel:
    """The window's side of the two pipes."""

    def __init__(self, to_backend, from_backend):
        self.out = to_backend
        self.inp = from_backend
        self.next_id = 1
        self.events: list[dict] = []
        self.controls: list[list[bytes]] = []

    def _read_exact(self, count: int) -> bytes:
        data = b""
        while len(data) < count:
            chunk = self.inp.read(count - len(data))
            if not chunk:
                raise EOFError("the backend closed the pipe")
            data += chunk
        return data

    def frame(self):
        words = self.inp.readline().split()
        if not words:
            raise EOFError("the backend closed the pipe")
        if words[0] == b"RES":
            head = self._read_exact(int(words[3]))
            body = self._read_exact(int(words[4]))
            return "RES", int(words[1]), int(words[2]), head, body
        if words[0] == b"EVT":
            return "EVT", json.loads(self._read_exact(int(words[1])))
        return "CTL", words[1:]

    def send_raw(self, data: bytes) -> None:
        self.out.write(data)
        self.out.flush()

    def ask(self, method: str, path: str, body: bytes = b""):
        """(status, headers, body) of the answer to one request; events and controls met on the way are kept."""
        request_id = self.next_id
        self.next_id += 1
        encoded = path.encode("utf-8")
        self.send_raw(f"REQ {request_id} {method} {len(encoded)} {len(body)}\n".encode("ascii") + encoded + body)
        while True:
            got = self.frame()
            if got[0] == "RES" and got[1] == request_id:
                headers = dict(line.split(": ", 1) for line in got[3].decode("latin-1").split("\r\n") if line)
                return got[2], headers, got[4]
            if got[0] == "EVT":
                self.events.append(got[1])
            elif got[0] == "CTL":
                self.controls.append(got[1])

    def until_control(self, word: bytes):
        while True:
            got = self.frame()
            if got[0] == "CTL" and got[1][0] == word:
                return got[1]
            if got[0] == "EVT":
                self.events.append(got[1])


class InProcess(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="cognac-pipe-test-")
        cls.binds = []
        cls.patch = mock.patch.object(socket.socket, "bind", side_effect=lambda *a, **k: cls.binds.append(a))
        cls.patch.start()
        cls.server = pipe.load_server()
        cls.app = cls.server.App(settings_dir=cls.tmp, can_run=False)
        to_backend_r, to_backend_w = os.pipe()
        from_backend_r, from_backend_w = os.pipe()
        cls.bridge = pipe.Bridge(cls.server, cls.app, os.fdopen(to_backend_r, "rb"), os.fdopen(from_backend_w, "wb"))
        cls.channel = Channel(os.fdopen(to_backend_w, "wb"), os.fdopen(from_backend_r, "rb"))
        cls.thread = threading.Thread(target=cls.bridge.run, daemon=True)
        cls.thread.start()
        cls.channel.until_control(b"ready")

    @classmethod
    def tearDownClass(cls):
        cls.channel.out.close()
        cls.thread.join(10)
        cls.app.stop(wait=1.0)
        cls.patch.stop()
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def test_the_page_is_served_without_a_token_from_the_window(self):
        status, headers, body = self.channel.ask("GET", "/")
        self.assertEqual(status, 200)
        self.assertTrue(headers["Content-Type"].startswith("text/html"))
        self.assertIn(b'<meta name="cognac-token"', body)
        self.assertIn("Content-Security-Policy", headers)
        self.assertNotIn("Set-Cookie", headers)            # a cookie proves a browser page: there is none here
        self.assertNotIn("Content-Length", headers)

    def test_a_file_of_the_page(self):
        status, headers, body = self.channel.ask("GET", "/js/api.js")
        self.assertEqual(status, 200)
        self.assertTrue(headers["Content-Type"].startswith("text/javascript"))
        with open(os.path.join(REPO, "launcher", "cognac", "web", "js", "api.js"), "rb") as f:
            self.assertEqual(body, f.read())

    def test_api_answers_with_the_servers_envelope(self):
        status, headers, body = self.channel.ask("GET", "/api/state")
        self.assertEqual(status, 200)
        envelope = json.loads(body)
        self.assertTrue(envelope["ok"])
        self.assertIn("data", envelope)
        status, _headers, body = self.channel.ask("GET", "/api/no-such-thing")
        self.assertEqual(status, 404)
        self.assertFalse(json.loads(body)["ok"])

    def test_a_post_reaches_the_server(self):
        status, _headers, body = self.channel.ask("POST", "/api/state", b"{}")
        self.assertEqual(status, 405)                      # the route exists for GET: the server's own answer
        self.assertFalse(json.loads(body)["ok"])
        status, _headers, body = self.channel.ask("POST", "/api/state", b"not json")
        self.assertEqual(status, 400)

    def test_what_is_refused(self):
        for method, path, body, expected in (
                ("PUT", "/api/state", b"", 405),
                ("GET", "/api/state extra", b"", 400),
                ("GET", "/api/state\r\nX-Injected: 1", b"", 400),
                ("GET", "api/state", b"", 400),
                ("GET", "/api/events", b"", 404),
                ("GET", "/api/state", b"{}", 400),
        ):
            with self.subTest(path=path, method=method):
                status, _headers, answer = self.channel.ask(method, path, body)
                self.assertEqual(status, expected)
                self.assertFalse(json.loads(answer)["ok"])

    def test_an_oversized_body_is_refused_and_the_stream_stays_in_step(self):
        big = b"x" * (self.server.MAX_BODY + 1)
        status, _headers, _body = self.channel.ask("POST", "/api/state", big)
        self.assertEqual(status, 413)
        status, _headers, body = self.channel.ask("GET", "/hello")
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(body)["data"]["app"], "cognac-launcher")

    def test_requests_in_parallel_get_their_own_answers(self):
        first = self.channel.next_id
        paths = ["/hello", "/api/state", "/css/tokens.css", "/hello"]
        for offset, path in enumerate(paths):
            encoded = path.encode()
            self.channel.send_raw(f"REQ {first + offset} GET {len(encoded)} 0\n".encode() + encoded)
        self.channel.next_id += len(paths)
        seen = {}
        while len(seen) < len(paths):
            got = self.channel.frame()
            if got[0] == "RES":
                seen[got[1]] = got[2]
        self.assertEqual(sorted(seen), list(range(first, first + len(paths))))
        self.assertEqual(seen[first], 200)

    def test_events_arrive_as_frames(self):
        self.app.ctx.bus.publish("pipe-test", {"n": 7})
        self.channel.ask("GET", "/hello")
        for _ in range(50):
            if any(event.get("topic") == "pipe-test" for event in self.channel.events):
                break
            self.channel.ask("GET", "/hello")
        topics = [event.get("topic") for event in self.channel.events]
        self.assertIn("hello", topics)
        mine = [event for event in self.channel.events if event.get("topic") == "pipe-test"]
        self.assertEqual(mine[0]["data"], {"n": 7})

    def test_busy_is_answered(self):
        self.channel.send_raw(b"QRY busy\n")
        self.assertEqual(self.channel.until_control(b"busy"), [b"busy", b"0"])

    def test_nothing_bound_a_socket(self):
        self.channel.ask("GET", "/api/state")
        self.assertEqual(self.binds, [])


class CheckRequest(unittest.TestCase):
    def test_rules(self):
        ok = pipe.check_request
        self.assertIsNone(ok(b"GET", b"/", b"", 100))
        self.assertIsNone(ok(b"GET", b"/api/library/saves?sort=new&x=%D0%B0", b"", 100))
        self.assertIsNone(ok(b"POST", b"/api/config/profile", b"{}", 100))
        self.assertEqual(ok(b"DELETE", b"/", b"", 100)[0], 405)
        self.assertEqual(ok(b"GET", b"/" + b"a" * pipe.MAX_PATH_BYTES, b"", 100)[0], 400)
        self.assertEqual(ok(b"GET", "/привет".encode(), b"", 100)[0], 400)     # not ASCII: the page percent-encodes
        self.assertEqual(ok(b"GET", b"/a\tb", b"", 100)[0], 400)
        self.assertEqual(ok(b"GET", b"/api/events?x=1", b"", 100)[0], 404)
        self.assertEqual(ok(b"POST", b"/api/x", b"y" * 101, 100)[0], 413)


class AsTheWindowStartsIt(unittest.TestCase):
    def test_ready_answer_and_end_of_input(self):
        tmp = tempfile.mkdtemp(prefix="cognac-pipe-proc-")
        try:
            process = subprocess.Popen(
                [sys.executable, "-X", "utf8", "-I", PIPE, "--no-run", "--settings-dir", tmp],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=REPO)
            channel = Channel(process.stdin, process.stdout)
            try:
                channel.until_control(b"ready")
                status, _headers, body = channel.ask("GET", "/hello")
                self.assertEqual(status, 200)
                self.assertEqual(json.loads(body)["data"]["app"], "cognac-launcher")
                status, _headers, body = channel.ask("GET", "/api/state")
                self.assertEqual(status, 200)
                self.assertTrue(json.loads(body)["ok"])
            finally:
                process.stdin.close()
            code = process.wait(timeout=30)
            errors = process.stderr.read().decode("utf-8", "replace")
            process.stdout.close()
            process.stderr.close()
            self.assertEqual(code, 0, errors)
            self.assertIn("no port", errors)               # its own lines went to standard error, not the channel
        finally:
            shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    unittest.main(verbosity=1)
