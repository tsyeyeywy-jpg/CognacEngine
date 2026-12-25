#!/usr/bin/env python3
"""Cognac Launcher: what every backend module shares.

    Context (ctx)   the core (tools/leonida_launcher.py), the checkout, the settings folder, the event bus, the
                    background jobs, the output log and the other backend modules
    ApiError        an answer that is an error the user reads (text in the page's language, an HTTP status)
    EventBus        server-sent events: bounded queues, publish never blocks
    Jobs            background jobs with progress, a result and cancelling
    arg_*           checks of what a request carries
    memory_status, find_windows, close_window, process_alive, disk_usage    small Windows helpers (ctypes)

Standard library only; runs under `python -I` on Python 3.12 and newer. Under -I this folder is not on sys.path, so
the module is loaded by path under the name "cognac_common": the server does it first, and every backend/<name>.py
starts with the few lines CONTRACT.md gives so that it can also be loaded alone in a test. CONTRACT.md is the written
form of what is here.
"""
from __future__ import annotations

import base64
import codecs
import collections
import copy
import ctypes
import importlib.util
import json
import math
import os
import re
import secrets
import shutil
import subprocess
import tempfile
import sys
import threading
import time
import traceback

VERSION = "1.7.0"
APP_NAME = "Cognac Launcher"
HERE = os.path.dirname(os.path.abspath(__file__))          # launcher/cognac/backend
ROOT = os.path.dirname(HERE)                               # launcher/cognac
REPO = os.path.dirname(os.path.dirname(ROOT))              # the checkout
WINDOWS = os.name == "nt"
# The backend modules, in the order they are loaded and started.
MODULES = ("install", "runtimes", "config", "hardware", "runner", "controls", "library", "maintenance", "shaders",
           "appearance", "components", "tuning", "transfers", "updates")
LOG_LINES = 4000            # lines of output kept for a page that opens later (GET /api/log)
LOG_LINE_CHARS = 4000       # a longer line of output is cut
JOBS_KEPT = 60              # finished jobs whose result can still be fetched
PROGRESS_EVERY = 0.1        # seconds between two "job" events of one job's progress
STATUS_FRESH_MS = 10000     # a run-status.json not rewritten for this long is not a running game's
GAME_PROGRAMS = ("leonida.exe", "leonida_sm.exe")      # the runtime and its Smooth Motion copy (core.game_running)
NO_WINDOW = subprocess.CREATE_NO_WINDOW if WINDOWS else 0


# ---------------------------------------------------------------- modules by path

_load_lock = threading.RLock()


# ---------------------------------------------------------------- the former name (VictoriaEngine, VICTORA)

FORMER_SETTINGS_DIR = "victora"
# The GitHub repository was renamed with the product (GitHub sends the former address on to the new one).
_FORMER_REPO = (b"tsyeyeywy-jpg/VictoriaEngine", b"tsyeyeywy-jpg/CognacEngine")
_FORMER_KEEP = re.compile(rb"https?://[^\s\"'<>`)\]]+"
                          rb"|[A-Za-z]:(?:\\\\|\\|/)+VictoriaEngine[A-Za-z0-9_.-]*")
_FORMER_PATH = re.compile(rb'"[A-Za-z]:(?:\\\\|/)[^"\r\n]*"')       # an absolute path, a whole JSON string
_FORMER_NAMES = ((b"Victoria Engine", b"Cognac"), (b"VICTORIA ENGINE", b"COGNAC"), (b"VictoriaEngine", b"Cognac"),
                 (b"victoriaengine", b"cognac"), (b"VICTORIAENGINE", b"COGNAC"), (b"VICTORA Engine", b"Cognac"),
                 (b"VICTORIA", b"COGNAC"), (b"Victoria", b"Cognac"), (b"victoria", b"cognac"),
                 (b"VICTORA", b"COGNAC"), (b"Victora", b"Cognac"), (b"victora", b"cognac"))


def rename_former(data: bytes) -> bytes:
    """Text of the former name read as Cognac's: VictoriaEngine, victoria-package, bin\\VictoriaEngine.exe, VICTORIA_*.
    The GitHub repository's id becomes its new one (tsyeyeywy-jpg/CognacEngine), in a web address too; the rest of a
    web address and the folders a user named VictoriaEngine (D:\\VictoriaEngine-3060) are left as they are: those
    are still where they were (a release's files keep their names)."""
    kept: list[bytes] = []

    def hold(match: re.Match) -> bytes:
        kept.append(match.group(0))
        return b"\0K%d\0" % (len(kept) - 1)

    def hold_folder(match: re.Match) -> bytes:      # what is there under its name keeps it: the player's folders
        try:
            there = os.path.exists(json.loads(match.group(0)))
        except ValueError:
            there = False
        return hold(match) if there else match.group(0)

    work = _FORMER_PATH.sub(hold_folder, data.replace(*_FORMER_REPO))
    work = _FORMER_KEEP.sub(hold, work)
    for old, new in _FORMER_NAMES:
        work = work.replace(old, new)
    return re.sub(rb"\0K(\d+)\0", lambda m: kept[int(m.group(1))], work)


def adopt_former_settings(config_dir: str, name: str = "cognac") -> bool:
    """The launcher's settings under its former name (%APPDATA%\\Leonida\\victora) copied once to its own folder, the
    former names in its JSON files read as Cognac's (rename_former). The former folder is left as it was, a backup.
    True when it copied; False when there is nothing to copy or the new folder is there already."""
    now = os.path.join(config_dir, name)
    former = os.path.join(config_dir, FORMER_SETTINGS_DIR)
    if os.path.exists(now) or not os.path.isdir(former):
        return False
    staging = tempfile.mkdtemp(prefix=name + "-", dir=config_dir)
    try:
        target = os.path.join(staging, name)
        shutil.copytree(former, target)
        for entry in os.scandir(target):
            if entry.is_file() and entry.name.casefold().endswith(".json"):
                with open(entry.path, "rb") as f:
                    data = f.read()
                renamed = rename_former(data)
                if renamed != data:
                    with open(entry.path, "wb") as f:
                        f.write(renamed)
        os.replace(target, now)
    finally:
        shutil.rmtree(staging, ignore_errors=True)
    return True


def _same_file(a: str | None, b: str) -> bool:
    return bool(a) and os.path.normcase(os.path.abspath(a)) == os.path.normcase(os.path.abspath(b))


def load_by_path(name: str, path: str, fresh: bool = False):
    """The module in the file `path`, under the name `name` in sys.modules. A module already loaded from that same
    file is returned as it is (so that there is one ApiError class, one core), unless `fresh` asks for a new one."""
    with _load_lock:
        module = sys.modules.get(name)
        if module is not None and not fresh and _same_file(getattr(module, "__file__", None), path):
            return module
        spec = importlib.util.spec_from_file_location(name, path)
        if spec is None or spec.loader is None:
            raise ImportError(f"cannot load {path}")
        previous = sys.modules.get(name)
        module = importlib.util.module_from_spec(spec)
        sys.modules[name] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            if previous is not None:
                sys.modules[name] = previous
            else:
                sys.modules.pop(name, None)
            raise
        return module


# The texts the user reads (backend/i18n.py): every backend module takes Msg, tr and pl from here. English is the
# default; set_language() switches at run time, and localize() puts every Msg of an answer into the language.
_i18n = load_by_path("cognac_i18n", os.path.join(HERE, "i18n.py"))
Msg, tr, pl, plural, localize = _i18n.Msg, _i18n.tr, _i18n.pl, _i18n.plural, _i18n.localize
language, set_language, LANGUAGES = _i18n.language, _i18n.set_language, _i18n.LANGUAGES


def load_core():
    """tools/leonida_launcher.py: the tested functions of the first launcher (settings, marks, facts, mods, saves).
    Its texts are said through this module's tr() (it has an English fallback of its own)."""
    core = load_by_path("leonida_launcher", os.path.join(REPO, "tools", "leonida_launcher.py"))
    core.tr = tr
    return core


def load_modules(ctx: "Context", names: tuple = MODULES, folder: str = HERE, fresh: bool = False) -> None:
    """Loads backend/<name>.py for every name into ctx.modules. One that does not load is written down in
    ctx.module_errors and the others go on."""
    for name in names:
        try:
            module = load_by_path("cognac_" + name, os.path.join(folder, name + ".py"), fresh=fresh)
        except Exception as err:   # a module of another agent: whatever it raises must not stop the launcher
            ctx.module_errors[name] = f"{type(err).__name__}: {err}"
            ctx.modules.pop(name, None)
            traceback.print_exc()
            continue
        ctx.modules[name] = module
        ctx.module_errors.pop(name, None)


# ---------------------------------------------------------------- answers

class ApiError(Exception):
    """An error the user reads: `message` is Russian text for the page, `status` the HTTP status. Named arguments
    become "details" of the answer ({"ok": false, "message": ..., "details": {...}})."""

    def __init__(self, message: str, status: int = 400, **details):
        super().__init__(message)
        self.message = message if isinstance(message, str) else str(message)   # a Msg stays one (localize)
        self.status = int(status)
        self.details = details


class File:
    """A handler's answer that is a file of the PC, not JSON (a picture, a log to save). Only for GET routes under
    /media/<module>/: `path` comes from the module's own lists, never from the request."""

    def __init__(self, path: str, content_type: str, download_name: str | None = None):
        self.path = path
        self.content_type = content_type
        self.download_name = download_name


class Bytes:
    """A handler's answer that is bytes made on the spot (GET routes under /media/<module>/)."""

    def __init__(self, data: bytes, content_type: str, download_name: str | None = None):
        self.data = bytes(data)
        self.content_type = content_type
        self.download_name = download_name


def preview(command: list) -> dict:
    """What a handler answers instead of starting `command` when ctx.can_run is False."""
    return {"preview": True, "would_run": [str(word) for word in command]}


def _finite(value: object) -> object:
    """`value` with every NaN and infinity made None: JSON has no word for them and a page's JSON.parse stops there."""
    if isinstance(value, float):
        return value if math.isfinite(value) else None
    if isinstance(value, dict):
        return {str(key): _finite(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [_finite(item) for item in value]
    return value


def to_json(data: object, indent: int | None = None) -> str:
    """JSON text of `data` on one line (or indented), Cyrillic as it is, NaN and infinities as null. TypeError when
    something in it is not JSON."""
    try:
        return json.dumps(data, ensure_ascii=False, allow_nan=False, indent=indent)
    except ValueError:
        return json.dumps(_finite(data), ensure_ascii=False, allow_nan=False, indent=indent)


# ---------------------------------------------------------------- what a request carries

_MISSING = object()


def _raw(body: dict, key: str, default: object):
    value = body.get(key, _MISSING) if isinstance(body, dict) else _MISSING
    if value is _MISSING or value is None:
        if default is _MISSING:
            raise ApiError(tr('The request has no "{0}" parameter.', (key)))
        return _MISSING
    return value


def arg_str(body: dict, key: str, default: object = _MISSING, max_len: int = 1000, strip: bool = True) -> str:
    """The text `key` of a request; ApiError when it is absent (and there is no default), not text or too long."""
    value = _raw(body, key, default)
    if value is _MISSING:
        return default
    if not isinstance(value, str):
        raise ApiError(tr('Parameter "{0}" must be a string.', (key)))
    value = value.strip() if strip else value
    if len(value) > max_len:
        raise ApiError(tr('Parameter "{0}" is longer than {1} characters.', (key), (max_len)))
    return value


def arg_bool(body: dict, key: str, default: object = _MISSING) -> bool:
    """true or false; a query's "1", "0", "true", "false" too."""
    value = _raw(body, key, default)
    if value is _MISSING:
        return default
    if isinstance(value, bool):
        return value
    if isinstance(value, str) and value.lower() in ("1", "true", "on", "yes"):
        return True
    if isinstance(value, str) and value.lower() in ("0", "false", "off", "no"):
        return False
    raise ApiError(tr('Parameter "{0}" must be true or false.', (key)))


def _range_text(lo: float | None, hi: float | None) -> str:
    if lo is not None and hi is not None:
        return tr('from {0:g} to {1:g}', (lo), (hi))
    return tr('at least {0:g}', (lo)) if lo is not None else tr('at most {0:g}', (hi))


def arg_int(body: dict, key: str, default: object = _MISSING, lo: int | None = None, hi: int | None = None) -> int:
    """A whole number between `lo` and `hi`; a query's digits too."""
    value = _raw(body, key, default)
    if value is _MISSING:
        return default
    if isinstance(value, str) and re.fullmatch(r"[+-]?\d{1,18}", value.strip()):
        value = int(value.strip())
    if isinstance(value, float) and value.is_integer():
        value = int(value)
    if isinstance(value, bool) or not isinstance(value, int):
        raise ApiError(tr('Parameter "{0}" must be an integer.', (key)))
    if (lo is not None and value < lo) or (hi is not None and value > hi):
        raise ApiError(tr('Parameter "{0}" must be {1}.', (key), (_range_text(lo, hi))))
    return value


def arg_float(body: dict, key: str, default: object = _MISSING, lo: float | None = None,
              hi: float | None = None) -> float:
    """A number between `lo` and `hi`; a query's text too. NaN and infinities are refused."""
    value = _raw(body, key, default)
    if value is _MISSING:
        return default
    if isinstance(value, str):
        try:
            value = float(value.strip().replace(",", "."))
        except ValueError:
            raise ApiError(tr('Parameter "{0}" must be a number.', (key))) from None
    if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value):
        raise ApiError(tr('Parameter "{0}" must be a number.', (key)))
    if (lo is not None and value < lo) or (hi is not None and value > hi):
        raise ApiError(tr('Parameter "{0}" must be {1}.', (key), (_range_text(lo, hi))))
    return float(value)


def arg_choice(body: dict, key: str, choices, default: object = _MISSING):
    """One of `choices` (compared with its own type: "8" is not 8)."""
    value = _raw(body, key, default)
    if value is _MISSING:
        return default
    for choice in choices:
        if type(choice) is type(value) and choice == value:
            return choice
    shown = ", ".join(str(choice) for choice in choices)
    raise ApiError(tr('Parameter "{0}": no such value. Possible: {1}.', (key), (shown)))


# ---------------------------------------------------------------- JSON files

def read_json_file(path: str, default: object = None) -> object:
    """The JSON in `path`; a copy of `default` when there is no file, it cannot be read, it is not JSON, or it is
    not the kind of thing `default` is (a list where a dict is kept). A file that is not JSON is kept beside itself
    as <name>.corrupt, so that what was in it can still be looked at. A byte order mark at its start is read over
    (Windows PowerShell's `-Encoding utf8` and some editors write one): such a file is JSON all the same, and until
    2026-12-15 it was put aside as .corrupt and its settings were lost."""
    try:
        with open(path, encoding="utf-8-sig") as f:
            data = json.load(f)
    except FileNotFoundError:
        return copy.deepcopy(default)
    except (UnicodeDecodeError, ValueError):
        try:
            os.replace(path, path + ".corrupt")
        except OSError:
            pass
        return copy.deepcopy(default)
    except OSError:
        return copy.deepcopy(default)
    if default is not None and isinstance(default, (dict, list)) and not isinstance(data, type(default)):
        return copy.deepcopy(default)
    return data


def write_json_file(path: str, data: object) -> None:
    """Writes `data` as JSON into `path` whole or not at all: a file beside it is written first and put in its place
    in one step, so a reader never finds half a file."""
    text = to_json(data, indent=2) + "\n"
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    part = f"{path}.{os.getpid()}-{threading.get_ident()}.part"
    try:
        with open(part, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
            f.flush()
            os.fsync(f.fileno())
        for attempt in range(40):
            try:
                os.replace(part, path)
                return
            except PermissionError:      # Windows: another program has the file open at this moment
                if attempt == 39:
                    raise
                time.sleep(0.025)
    finally:
        try:
            os.remove(part)
        except OSError:
            pass


_JSON_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}")


# ---------------------------------------------------------------- events

class Listener:
    """One page's queue of events. It holds `limit` events at the most: a page that stopped reading loses the oldest
    ones, is told how many (take_lost) and asks for the whole state again."""

    def __init__(self, limit: int):
        self._items: collections.deque = collections.deque()
        self._limit = max(1, limit)
        self._ready = threading.Condition()
        self._lost = 0

    def put(self, event: tuple) -> None:
        with self._ready:
            if len(self._items) >= self._limit:
                self._items.popleft()
                self._lost += 1
            self._items.append(event)
            self._ready.notify()

    def get(self, timeout: float | None = None) -> tuple | None:
        """The next event as (seq, topic, text of {"topic", "data", "seq"}); None when none came in `timeout`."""
        with self._ready:
            if not self._items:
                self._ready.wait(timeout)
            return self._items.popleft() if self._items else None

    def take_lost(self) -> int:
        with self._ready:
            lost, self._lost = self._lost, 0
            return lost

    def __len__(self) -> int:
        with self._ready:
            return len(self._items)


class EventBus:
    """What the pages are told as it happens (GET /api/events). publish() never waits for a page."""

    def __init__(self, limit: int = 2000):
        self._lock = threading.Lock()
        self._listeners: list[Listener] = []
        self._limit = limit
        self._seq = 0
        self._last: dict = {}
        self._left_at = time.monotonic()
        self._ever = False

    def publish(self, topic: str, data: object = None) -> int:
        """Sends `data` (anything JSON) to every page under `topic`; returns the event's number. TypeError when
        `data` is not JSON: the mistake shows where it was made, not in a page's stream."""
        if not isinstance(topic, str) or not re.fullmatch(r"[a-z][a-z0-9_-]{0,31}", topic):
            raise ValueError(f"not a topic name: {topic!r}")
        with self._lock:
            self._seq += 1
            seq = self._seq
            text = to_json(localize({"topic": topic, "data": data, "seq": seq}))
            self._last[topic] = data
            listeners = list(self._listeners)
        for listener in listeners:
            listener.put((seq, topic, text))
        return seq

    def subscribe(self) -> Listener:
        listener = Listener(self._limit)
        with self._lock:
            self._listeners.append(listener)
            self._ever = True
        return listener

    def unsubscribe(self, listener: Listener) -> None:
        with self._lock:
            if listener in self._listeners:
                self._listeners.remove(listener)
            self._left_at = time.monotonic()

    def count(self) -> int:
        """How many pages are listening now."""
        with self._lock:
            return len(self._listeners)

    def ever(self) -> bool:
        """Whether a page has ever listened."""
        with self._lock:
            return self._ever

    def idle_seconds(self) -> float:
        """Seconds since the last page went away; 0 while one listens."""
        with self._lock:
            return 0.0 if self._listeners else time.monotonic() - self._left_at

    def last(self, topic: str, default: object = None) -> object:
        """What was published last under `topic`."""
        with self._lock:
            return self._last.get(topic, default)

    @property
    def seq(self) -> int:
        with self._lock:
            return self._seq


# ---------------------------------------------------------------- jobs

class JobCancelled(Exception):
    """Raised inside a job's function by progress() and progress.check() once the job was cancelled."""


class _Job:
    __slots__ = ("id", "name", "title", "quiet", "state", "done", "total", "text", "result", "error", "started",
                 "ended", "cancel", "hooks", "finished", "published")

    def __init__(self, name: str, title: str, quiet: bool):
        self.id = "j" + secrets.token_hex(6)
        self.name = name
        self.title = title
        self.quiet = quiet
        self.state = "running"
        self.done: float | None = None
        self.total: float | None = None
        self.text = ""
        self.result: object = None
        self.error: str | None = None
        self.started = time.time()
        self.ended: float | None = None
        self.cancel = threading.Event()
        self.hooks: list = []
        self.finished = threading.Event()
        self.published = 0.0

    def snapshot(self) -> dict:
        return {"id": self.id, "name": self.name, "title": self.title, "quiet": self.quiet, "state": self.state,
                "done": self.done, "total": self.total, "text": self.text, "result": self.result,
                "error": self.error, "started": self.started, "ended": self.ended,
                "cancel_requested": self.cancel.is_set()}


class Progress:
    """What a job's function is given.

        progress(done, total, text)   reports (any of the three may be None: it is then left as it was) and raises
                                      JobCancelled once the job was cancelled
        progress.cancelled            True once the job was cancelled
        progress.check()              raises JobCancelled once the job was cancelled
        progress.wait(seconds)        sleeps; True when the job was cancelled meanwhile
        progress.on_cancel(fn)        fn() is called once when the job is cancelled (to end a child process)
    """

    def __init__(self, jobs: "Jobs", job: _Job):
        self._jobs = jobs
        self._job = job

    def __call__(self, done: float | None = None, total: float | None = None, text: str | None = None) -> None:
        self.check()
        self._jobs._progress(self._job, done, total, text)

    @property
    def cancelled(self) -> bool:
        return self._job.cancel.is_set()

    @property
    def job_id(self) -> str:
        return self._job.id

    def check(self) -> None:
        if self._job.cancel.is_set():
            raise JobCancelled()

    def wait(self, seconds: float) -> bool:
        return self._job.cancel.wait(seconds)

    def on_cancel(self, fn) -> None:
        with self._jobs._lock:
            already = self._job.cancel.is_set()
            if not already:
                self._job.hooks.append(fn)
        if already:
            fn()


class Jobs:
    """Background jobs: a thread each, progress as "job" events, a result kept for the page, cancelling.

        job_id = ctx.jobs.start("verify", work, title=tr('Checking game files'))
        def work(progress):
            for i, name in enumerate(names):
                progress(i, len(names), name)      # raises JobCancelled once cancelled
                ...
            return {"bad": bad}                     # the job's result, a dict or None

    A job ends as "done" (its result is kept), "failed" (an ApiError's text, or the exception's) or "cancelled".
    """

    def __init__(self, bus: EventBus):
        self._bus = bus
        self._lock = threading.RLock()
        self._jobs: collections.OrderedDict = collections.OrderedDict()

    def start(self, name: str, fn, title: str | None = None, unique: bool = True, quiet: bool = False) -> str:
        """Starts fn(progress) on a thread of its own and returns the job's id. `title` is what the page shows
        (Russian); with `unique` a second job of the same name is refused while the first runs; a `quiet` job is not
        shown in the page's list of running jobs."""
        with self._lock:
            if unique and any(job.name == name and job.state == "running" for job in self._jobs.values()):
                raise ApiError(tr('Already running: {0}. Wait for it to end or cancel it.', (title or name)), status=409)
            job = _Job(name, title or name, quiet)
            self._jobs[job.id] = job
            self._trim()
        self._publish(job)
        threading.Thread(target=self._run, args=(job, fn), name=f"cognac-job-{name}", daemon=True).start()
        return job.id

    def _trim(self) -> None:
        ended = [job_id for job_id, job in self._jobs.items() if job.state != "running"]
        for job_id in ended[:max(0, len(ended) - JOBS_KEPT)]:
            del self._jobs[job_id]

    def _run(self, job: _Job, fn) -> None:
        state, result, error = "done", None, None
        try:
            result = fn(Progress(self, job))
            if result is not None and not isinstance(result, dict):
                raise TypeError(f"a job returns a dict or None, not {type(result).__name__}")
            to_json(result)     # a result a page cannot be sent is a mistake of the job, said here
        except JobCancelled:
            state = "cancelled"
        except ApiError as err:
            state, error = "failed", err.message
        except Exception as err:   # the job's own mistake must not end the launcher
            traceback.print_exc()
            state, error, result = "failed", tr('Internal error: {0}: {1}', (type(err).__name__), (err)), None
        with self._lock:
            job.state, job.result, job.error = state, result if state == "done" else None, error
            job.ended = time.time()
            job.hooks.clear()
        self._publish(job)
        job.finished.set()

    def _progress(self, job: _Job, done, total, text) -> None:
        with self._lock:
            if done is not None:
                job.done = done
            if total is not None:
                job.total = total
            if text is not None:
                job.text = str(text)
            now = time.monotonic()
            if now - job.published < PROGRESS_EVERY:
                return
            job.published = now
        self._publish(job)

    def _publish(self, job: _Job) -> None:
        with self._lock:
            snapshot = job.snapshot()
        self._bus.publish("job", snapshot)

    def get(self, job_id: str) -> dict | None:
        """The job as the page sees it; None when there is none of that id (any more)."""
        with self._lock:
            job = self._jobs.get(job_id)
            return job.snapshot() if job else None

    def list(self) -> list[dict]:
        """Every job that runs or ended lately, the newest first."""
        with self._lock:
            return [job.snapshot() for job in reversed(self._jobs.values())]

    def running(self, name: str | None = None) -> bool:
        """Whether a job runs (one of that name, when given)."""
        with self._lock:
            return any(job.state == "running" and (name is None or job.name == name) for job in self._jobs.values())

    def cancel(self, job_id: str) -> dict | None:
        """Asks the job to stop: its progress() raises JobCancelled and its on_cancel hooks are called. Returns the
        job as it is now; None when there is none of that id."""
        with self._lock:
            job = self._jobs.get(job_id)
            if job is None:
                return None
            hooks: list = []
            if job.state == "running" and not job.cancel.is_set():
                job.cancel.set()
                hooks, job.hooks = job.hooks, []
        for hook in hooks:
            try:
                hook()
            except Exception:   # a hook's own mistake: the job is cancelled all the same
                traceback.print_exc()
        self._publish(job)
        return self.get(job_id)

    def wait(self, job_id: str, timeout: float | None = None) -> dict | None:
        """Waits for the job to end (for tests and for a job that needs another's result) and returns it."""
        with self._lock:
            job = self._jobs.get(job_id)
        if job is None:
            return None
        job.finished.wait(timeout)
        return self.get(job_id)


# ---------------------------------------------------------------- the context

_PICK_CODE = r"""
import sys, tkinter, tkinter.filedialog as dialog
mode, title, initial, name = sys.argv[1:5]
kinds = [tuple(text.split("|", 1)) for text in sys.argv[5:]]
root = tkinter.Tk()
root.withdraw()
root.attributes("-topmost", True)
options = {"parent": root}
if title:
    options["title"] = title
if initial:
    options["initialdir"] = initial
if mode == "folder":
    chosen = dialog.askdirectory(mustexist=True, **options)
else:
    if kinds:
        options["filetypes"] = kinds
    if mode == "save":
        if name:
            options["initialfile"] = name
        chosen = dialog.asksaveasfilename(**options)
    else:
        chosen = dialog.askopenfilename(**options)
sys.stdout.buffer.write((chosen or "").encode("utf-8"))
"""


# The same dialogs on Windows without Tkinter (the launcher's own Python has none): Windows PowerShell and Windows
# Forms, which are part of Windows. What is asked comes in environment variables and the answer goes to a UTF-8 file,
# so that no path is ever quoted on a command line and any letters survive.
_PICK_PS = r"""
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Application]::EnableVisualStyles()
$owner = New-Object System.Windows.Forms.Form
$owner.TopMost = $true; $owner.ShowInTaskbar = $false; $owner.Opacity = 0
$owner.StartPosition = 'CenterScreen'; $owner.Show(); $owner.Activate()
$mode = $env:COGNAC_PICK_MODE; $chosen = ''
if ($mode -eq 'folder') {
    $d = New-Object System.Windows.Forms.FolderBrowserDialog
    $d.Description = $env:COGNAC_PICK_TITLE; $d.ShowNewFolderButton = $true
    if ($env:COGNAC_PICK_INITIAL) { $d.SelectedPath = $env:COGNAC_PICK_INITIAL }
    if ($d.ShowDialog($owner) -eq 'OK') { $chosen = $d.SelectedPath }
} else {
    if ($mode -eq 'save') { $d = New-Object System.Windows.Forms.SaveFileDialog; $d.FileName = $env:COGNAC_PICK_NAME }
    else { $d = New-Object System.Windows.Forms.OpenFileDialog; $d.CheckFileExists = $true }
    $d.Title = $env:COGNAC_PICK_TITLE
    if ($env:COGNAC_PICK_FILTER) { $d.Filter = $env:COGNAC_PICK_FILTER }
    if ($env:COGNAC_PICK_INITIAL) { $d.InitialDirectory = $env:COGNAC_PICK_INITIAL }
    if ($d.ShowDialog($owner) -eq 'OK') { $chosen = $d.FileName }
}
$owner.Close()
[System.IO.File]::WriteAllText($env:COGNAC_PICK_OUT, $chosen, (New-Object System.Text.UTF8Encoding($false)))
"""


def _pick_filter(kinds: tuple) -> str:
    """(("Pictures", "*.png *.jpg"), ...) as a Windows Forms filter: "Pictures (*.png;*.jpg)|*.png;*.jpg"."""
    parts = []
    for label, pattern in kinds:
        patterns = ";".join(pattern.split())
        parts.append(f"{str(label).replace('|', ' ')} ({patterns})|{patterns}")
    return "|".join(parts)


def pick_with_powershell(mode: str, title: str, initial: str, name: str, kinds: tuple, timeout: float = 900):
    """Shows the dialog through Windows PowerShell; returns the path chosen ("" when closed), or None when PowerShell
    cannot show it. Raises subprocess.TimeoutExpired."""
    shell = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32", "WindowsPowerShell", "v1.0",
                         "powershell.exe")
    if not os.path.isfile(shell):
        return None
    out = os.path.join(tempfile.gettempdir(), f"cognac-pick-{os.getpid()}-{secrets.token_hex(4)}.txt")
    env = dict(os.environ, COGNAC_PICK_MODE=mode, COGNAC_PICK_TITLE=str(title or ""),
               COGNAC_PICK_INITIAL=initial or "", COGNAC_PICK_NAME=name or "",
               COGNAC_PICK_FILTER=_pick_filter(kinds), COGNAC_PICK_OUT=out)
    encoded = base64.b64encode(_PICK_PS.encode("utf-16-le")).decode("ascii")
    try:
        done = subprocess.run([shell, "-NoProfile", "-NonInteractive", "-STA", "-ExecutionPolicy", "Bypass",
                               "-EncodedCommand", encoded], capture_output=True, timeout=timeout, check=False,
                              stdin=subprocess.DEVNULL, env=env, creationflags=NO_WINDOW)
        if done.returncode != 0 or not os.path.isfile(out):
            return None
        with open(out, encoding="utf-8-sig") as f:
            return f.read().strip()
    finally:
        try:
            os.remove(out)
        except OSError:
            pass


class Context:
    """What a backend module is handed (as `ctx`) in routes(ctx), state(ctx), start(ctx), stop(ctx).

        ctx.core            tools/leonida_launcher.py (the first launcher's tested functions)
        ctx.repo            the checkout whose scripts and builds are meant
        ctx.can_run         False with --no-run and in tests: nothing is ever started then
        ctx.isolated        True when the settings folder was given (--settings-dir, tests): nothing of the user's
                            own settings, saves or mods is touched then
        ctx.settings_dir    where read_json/write_json keep their files
        ctx.bus             the EventBus;  ctx.jobs  the Jobs
    """

    def __init__(self, repo: str | None = None, settings_dir: str | None = None, can_run: bool = True, core=None):
        self.core = core if core is not None else load_core()
        self.repo = os.path.abspath(repo or REPO)
        self.can_run = bool(can_run)
        self.isolated = settings_dir is not None
        if settings_dir is not None:
            self.settings_dir = os.path.abspath(settings_dir)
            self.settings_path: str | None = os.path.join(self.settings_dir, "launcher.json")
        else:
            try:
                adopt_former_settings(self.core.config_dir())
            except OSError:
                traceback.print_exc()       # the launcher starts with default settings all the same
            self.settings_dir = os.path.join(self.core.config_dir(), "cognac")
            self.settings_path = None       # the core's own %APPDATA%\Leonida\launcher.json, shared with it
        self.bus = EventBus()
        self.jobs = Jobs(self.bus)
        self.modules: dict = {}
        self.module_errors: dict = {}
        self._lock = threading.RLock()
        self._pick = threading.Lock()
        self._log: collections.deque = collections.deque(maxlen=LOG_LINES)
        self._log_seq = 0
        if self.isolated and not os.path.isfile(self.settings_path):
            # A settings folder of its own starts with a data folder and a mods folder of its own inside it: a test
            # or a look around never lists, moves or deletes the user's real saves, caches and mods.
            self.save_settings({"data_dir": os.path.join(self.settings_dir, "data"),
                                "mods_dir": os.path.join(self.settings_dir, "mods")})

    # ---- the other modules

    def module(self, name: str):
        """Another backend module ("config", "hardware", "runner", ...); None when it did not load."""
        return self.modules.get(name)

    # ---- the launcher's own files

    def _json_path(self, name: str) -> str:
        stem = name[:-5] if name.endswith(".json") else name
        if not isinstance(name, str) or not _JSON_NAME.fullmatch(stem):
            raise ValueError(f"not a settings file name: {name!r} (letters, digits, - and _)")
        return os.path.join(self.settings_dir, stem + ".json")

    def read_json(self, name: str, default: object = None) -> object:
        """The launcher's own file <settings folder>\\<name>.json; a copy of `default` when it is not there or
        cannot be used (read_json_file)."""
        path = self._json_path(name)
        with self._lock:
            return read_json_file(path, default)

    def write_json(self, name: str, data: object) -> None:
        """Writes <settings folder>\\<name>.json whole or not at all."""
        path = self._json_path(name)
        with self._lock:
            write_json_file(path, data)

    def update_json(self, name: str, default: object, change) -> object:
        """Reads the file, hands what it holds to change(data), writes what change returns (or `data` itself when it
        returns None) and returns it; nothing else of this launcher reads or writes the file meanwhile."""
        with self._lock:
            data = self.read_json(name, default)
            changed = change(data)
            data = data if changed is None else changed
            self.write_json(name, data)
            return data

    # ---- the core's settings (launcher.json: the folders, shared with the first launcher)

    def settings(self) -> dict:
        """The core's settings (core.load_settings): game_dir, data_dir, mods_dir and the first launcher's options."""
        with self._lock:
            return self.core.load_settings(self.settings_path)

    def save_settings(self, settings: dict) -> dict:
        """Writes the core's settings (core.save_settings keeps the keys it knows) and returns them as kept."""
        with self._lock:
            self.core.save_settings(settings, self.settings_path)
            return self.core.load_settings(self.settings_path)

    def update_settings(self, **changes) -> dict:
        """The core's settings with `changes` laid over them, written and returned."""
        with self._lock:
            settings = self.settings()
            settings.update(changes)
            return self.save_settings(settings)

    def game_dir(self) -> str:
        """The game folder as set ("" when it is not)."""
        return self.settings()["game_dir"].strip()

    def data_root(self) -> str:
        """The data folder in use: the setting, else the start script's default (core.data_root)."""
        return self.core.data_root(self.settings())

    def mods_dir(self) -> str:
        """The mods folder in use: the setting, else <repo>\\mods."""
        return self.settings().get("mods_dir", "").strip() or os.path.join(self.repo, "mods")

    # ---- what the pages are told

    def log(self, *lines: object) -> None:
        """Adds lines to the launcher's output (the log box): kept for a page that opens later (GET /api/log) and
        sent to the open ones as topic "log" (a list of lines)."""
        texts = []
        for line in lines:
            for part in str(line).splitlines() or [""]:
                texts.append(part[:LOG_LINE_CHARS])
        if not texts:
            return
        with self._lock:
            self._log.extend(texts)
            self._log_seq = self.bus.publish("log", texts)

    def log_tail(self, limit: int = LOG_LINES) -> dict:
        """The last `limit` lines of the output and the number of the last "log" event they hold: a page drops the
        events up to that number, which it already has."""
        with self._lock:
            lines = list(self._log)
            return {"lines": lines[-max(0, limit):] if limit < len(lines) else lines, "seq": self._log_seq}

    def toast(self, text: str, kind: str = "info") -> None:
        """A short note in the corner of every open page; kind: info, ok, warn, bad."""
        self.bus.publish("toast", {"text": str(text), "kind": kind})

    def changed(self, module: str | None = None) -> None:
        """Says that what GET /api/state answers has changed (for `module`, or at all): the pages ask for it again."""
        self.bus.publish("changed", {"module": module})

    # ---- the game

    def game_running(self) -> bool:
        """Whether the game runs: one this launcher started (runner.is_running: the game or its shader
        preparation), or, outside tests, any other run on this PC (a script's, the first launcher's): a fresh
        run-status.json whose process lives, else a leonida.exe in the process list (hardware.process_rows: one
        system call, no tasklist; core.game_running only when that cannot be asked)."""
        runner = self.module("runner")
        try:
            if runner is not None and runner.is_running():
                return True
        except Exception:
            traceback.print_exc()
        return False if self.isolated else self._other_run()

    def _other_run(self) -> bool:
        try:
            status = self.core.read_status(os.path.join(self.core.local_data_dir(), "Leonida", "run-status.json"))
        except Exception:   # the core's reader: a file that does not read is no run
            status = None
        if isinstance(status, dict) and status.get("ended") is None and status.get("exit_code") is None:
            pid, updated = status.get("pid"), status.get("updated_unix_ms")
            if (isinstance(pid, int) and not isinstance(pid, bool) and isinstance(updated, (int, float))
                    and time.time() * 1000 - updated <= STATUS_FRESH_MS and process_alive(pid)):
                return True
        hardware = self.module("hardware")
        rows = getattr(hardware, "process_rows", None) if hardware is not None else None
        if callable(rows):
            try:
                found, source = rows()
                if source != "none":
                    names = set(GAME_PROGRAMS) | set(self.runtime_programs())
                    # The portable starter waits for this server and shares the runtime's basename.
                    return any(str(row.get("name") or "").casefold() in names
                               and not (row.get("pid") == os.getppid() and
                                        str(row.get("name") or "").casefold() in ("cognac.exe", "victoriaengine.exe"))
                               for row in found)
            except Exception:
                traceback.print_exc()
        return bool(self.core.game_running())

    def runtime_programs(self) -> list[str]:
        """The program names of the active runtime's game process (a VIctory executable is the game itself)."""
        runtimes = self.module("runtimes")
        record = None
        try:
            record = runtimes.active(self) if runtimes is not None else None
        except Exception:
            traceback.print_exc()
        if record and record.get("adapter") == "cognac-package":
            return [os.path.basename(str(record.get("exe", ""))).casefold()]
        if record and str(record.get("adapter", "")).endswith("-cli"):
            return [os.path.basename(str(record.get("path", ""))).casefold()]
        return []

    def require_no_game(self, what: str) -> None:
        """ApiError (409) while the game runs (or its shader preparation, started from here): `what` is the thing
        asked for, as "удалить сохранение"."""
        runner = self.module("runner")
        kind = None
        try:
            kind = runner.busy_kind() if runner is not None and callable(getattr(runner, "busy_kind", None)) else None
        except Exception:
            traceback.print_exc()
        if kind == "prepare":
            raise ApiError(tr('Shader preparation is running: wait for it to end or stop it to {0}.', (what)),
                           status=409)
        if self.game_running():
            raise ApiError(tr('The game is running: close it to {0}.', (what)), status=409)

    # ---- things only the PC's user may point at: a path never comes from the page

    def _pick_path(self, mode: str, title: str, initial: str, name: str, kinds: tuple) -> str:
        if not self.can_run:
            raise ApiError(Msg('Preview mode: the picker does not open.'), status=409)
        if not self._pick.acquire(blocking=False):
            raise ApiError(Msg('The picker is already open: find it on the taskbar.'), status=409)
        try:
            folder = initial if initial and os.path.isdir(initial) else ""
            if WINDOWS:
                try:
                    chosen = pick_with_powershell(mode, title, folder, name, tuple(kinds))
                except subprocess.TimeoutExpired:
                    raise ApiError(Msg('The picker was open too long and was closed.'), status=408) from None
                if chosen is not None:
                    return os.path.normpath(chosen) if chosen else ""
            command = [sys.executable, "-I", "-c", _PICK_CODE, mode, title, folder, name]
            command += [f"{label}|{pattern}" for label, pattern in kinds]
            try:    # a process of its own: Tk wants a main thread, and this is a request's thread
                done = subprocess.run(command, capture_output=True, timeout=900, check=False,
                                      stdin=subprocess.DEVNULL, creationflags=NO_WINDOW)
            except subprocess.TimeoutExpired:
                raise ApiError(Msg('The picker was open too long and was closed.'), status=408) from None
            except OSError as err:
                raise ApiError(tr('The picker did not open: {0}', (err)), status=500) from None
            if done.returncode != 0:
                raise ApiError(Msg('The picker did not open: neither Windows PowerShell nor Tkinter could show it.'), status=500)
            chosen = done.stdout.decode("utf-8", errors="replace").strip()
            return os.path.normpath(chosen) if chosen else ""
        finally:
            self._pick.release()

    def pick_folder(self, title: str = "", initial: str = "") -> str:
        """Opens the system's folder dialog on this PC and returns the folder chosen ("" when the dialog was
        closed). ApiError in preview mode and when a dialog is open already. Blocks until the user answers."""
        return self._pick_path("folder", title, initial, "", ())

    def pick_file(self, title: str = "", initial: str = "", kinds: tuple = (), save: bool = False,
                  name: str = "") -> str:
        """Opens the system's file dialog and returns the file chosen ("" when closed). `kinds` is
        (("Картинки", "*.png *.jpg"), ...); with `save` it asks where to save, `name` being the name offered."""
        return self._pick_path("save" if save else "file", title, initial, name, tuple(kinds))

    def open_folder(self, path: str) -> dict:
        """Shows a folder in Explorer (it is made when missing, as core.open_folder does). In preview mode nothing
        opens and the answer says what would have."""
        if not self.can_run:
            return {"preview": True, "would_open": path}
        try:
            self.core.open_folder(path)
        except OSError as err:
            raise ApiError(tr('Could not open folder {0}: {1}', (path), (err.strerror or err)), status=500) from None
        return {"opened": path}

    def open_file(self, path: str) -> dict:
        """Opens a file with the program Windows has for it (a log in the text editor)."""
        if not os.path.isfile(path):
            raise ApiError(tr('The file no longer exists: {0}', (path)), status=404)
        if not self.can_run:
            return {"preview": True, "would_open": path}
        try:
            if WINDOWS:
                os.startfile(path)  # noqa: S606 (a file from the module's own list, which the user asked to see)
            else:
                subprocess.Popen(["open" if sys.platform == "darwin" else "xdg-open", path])
        except OSError as err:
            raise ApiError(tr('Could not open file {0}: {1}', (path), (err.strerror or err)), status=500) from None
        return {"opened": path}


# ---------------------------------------------------------------- processes

def quiet_run(command: list, timeout: float = 10.0, cwd: str | None = None) -> tuple[int | None, str]:
    """(exit code, output) of a short console command, with no console window; (None, "") when it could not be
    started or did not end in `timeout` seconds. For looking things up (git, where), never for the game."""
    try:
        done = subprocess.run(command, capture_output=True, text=True, encoding="utf-8", errors="replace",
                              timeout=timeout, check=False, stdin=subprocess.DEVNULL, cwd=cwd,
                              creationflags=NO_WINDOW)
    except (OSError, subprocess.SubprocessError):
        return None, ""
    return done.returncode, done.stdout


def oem_codepage() -> str | None:
    """The console's OEM code page of this Windows as a codec name ("cp866" on a Russian system); None elsewhere.
    Windows PowerShell and cmd write a redirected console's text in it, so their own messages arrive that way."""
    if not WINDOWS:
        return None
    try:
        number = int(ctypes.windll.kernel32.GetOEMCP())
    except (AttributeError, OSError, ValueError):
        return None
    name = f"cp{number}"
    try:
        codecs.lookup(name)
    except LookupError:
        return None
    return name


def decode_line(raw: bytes, oem: str | None = None) -> str:
    """One line of a command's output as text: UTF-8 when it reads as UTF-8, else the OEM code page (Russian system
    messages arrive in cp866), else UTF-8 with the bytes that do not read replaced. The line ending is dropped."""
    data = bytes(raw).rstrip(b"\r\n")
    if data.startswith(b"\xef\xbb\xbf"):
        data = data[3:]
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        pass
    if oem:
        try:
            return data.decode(oem)
        except (UnicodeDecodeError, LookupError):
            pass
    return data.decode("utf-8", errors="replace")


def run_process(ctx: Context, command: list, cwd: str | None = None, on_line=None, progress: Progress | None = None,
                ) -> int:
    """Runs a console command to its end and returns its exit code, handing each line of its output to on_line(line)
    (ctx.log when not given). With a job's `progress`, cancelling the job ends the command and everything it started,
    and JobCancelled is raised. Refused in preview mode: a handler answers preview(command) instead of calling this.
    Never for the game itself: only the runner starts that."""
    if not ctx.can_run:
        raise ApiError(Msg('Preview mode: the command was not run.'), status=409, would_run=[str(c) for c in command])
    try:
        process = ctx.core.spawn([str(word) for word in command], cwd=cwd or ctx.repo)
    except OSError as err:
        raise ApiError(tr('Could not run {0}: {1}', (command[0]), (err.strerror or err)), status=500) from None
    kill_with_launcher(process)     # a tool's command never outlives the launcher, however the launcher ends
    if progress is not None:
        progress.on_cancel(lambda: ctx.core.stop_tree(process))
    emit = on_line if on_line is not None else ctx.log
    oem = oem_codepage()
    try:
        for raw in process.stdout:
            emit(decode_line(raw, oem))
    finally:
        code = process.wait()
    if progress is not None:
        progress.check()
    return code


# ---------------------------------------------------------------- Windows helpers (ctypes)

_dll_lock = threading.Lock()
_dlls: dict = {}


def _kernel32():
    with _dll_lock:
        if "kernel32" not in _dlls:
            from ctypes import wintypes
            dll = ctypes.WinDLL("kernel32", use_last_error=True)
            dll.GlobalMemoryStatusEx.argtypes = [ctypes.c_void_p]
            dll.GlobalMemoryStatusEx.restype = wintypes.BOOL
            dll.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
            dll.OpenProcess.restype = wintypes.HANDLE
            dll.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
            dll.WaitForSingleObject.restype = wintypes.DWORD
            dll.CloseHandle.argtypes = [wintypes.HANDLE]
            dll.CloseHandle.restype = wintypes.BOOL
            _dlls["kernel32"] = dll
        return _dlls["kernel32"]


def _user32():
    with _dll_lock:
        if "user32" not in _dlls:
            from ctypes import wintypes
            dll = ctypes.WinDLL("user32", use_last_error=True)
            each = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
            dll.EnumWindows.argtypes = [each, wintypes.LPARAM]
            dll.EnumWindows.restype = wintypes.BOOL
            dll.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
            dll.GetWindowThreadProcessId.restype = wintypes.DWORD
            dll.IsWindowVisible.argtypes = [wintypes.HWND]
            dll.IsWindowVisible.restype = wintypes.BOOL
            dll.IsWindow.argtypes = [wintypes.HWND]
            dll.IsWindow.restype = wintypes.BOOL
            dll.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
            dll.PostMessageW.restype = wintypes.BOOL
            dll.GetWindowTextLengthW.argtypes = [wintypes.HWND]
            dll.GetWindowTextLengthW.restype = ctypes.c_int
            dll.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
            dll.GetWindowTextW.restype = ctypes.c_int
            _dlls["user32"] = dll
            _dlls["user32.each"] = each
        return _dlls["user32"]


class _MemoryStatusEx(ctypes.Structure):
    _fields_ = [("dwLength", ctypes.c_uint32), ("dwMemoryLoad", ctypes.c_uint32),
                ("ullTotalPhys", ctypes.c_uint64), ("ullAvailPhys", ctypes.c_uint64),
                ("ullTotalPageFile", ctypes.c_uint64), ("ullAvailPageFile", ctypes.c_uint64),
                ("ullTotalVirtual", ctypes.c_uint64), ("ullAvailVirtual", ctypes.c_uint64),
                ("ullAvailExtendedVirtual", ctypes.c_uint64)]


def memory_status() -> dict | None:
    """The PC's memory at this moment, in MiB: {ram_total_mb, ram_free_mb, commit_limit_mb, commit_free_mb} (commit:
    RAM and page files together, what a start of the game is short of first). One call of GlobalMemoryStatusEx: it
    costs nothing and may be asked every second. None where it cannot be asked (not Windows)."""
    if not WINDOWS:
        return None
    status = _MemoryStatusEx()
    status.dwLength = ctypes.sizeof(status)
    if not _kernel32().GlobalMemoryStatusEx(ctypes.byref(status)):
        return None
    mib = 1024 * 1024
    return {"ram_total_mb": status.ullTotalPhys // mib, "ram_free_mb": status.ullAvailPhys // mib,
            "commit_limit_mb": status.ullTotalPageFile // mib, "commit_free_mb": status.ullAvailPageFile // mib}


def find_windows(pid: int, visible_only: bool = True) -> list[int]:
    """The top-level windows of the process `pid` (EnumWindows and GetWindowThreadProcessId), as window handles:
    the visible ones, or all of them. [] when it has none, and where there is no Windows."""
    if not WINDOWS or not isinstance(pid, int) or pid <= 0:
        return []
    from ctypes import wintypes
    user32 = _user32()
    found: list[int] = []

    def each(hwnd, _lparam):
        owner = wintypes.DWORD(0)
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and (not visible_only or user32.IsWindowVisible(hwnd)):
            found.append(int(hwnd or 0))
        return True

    callback = _dlls["user32.each"](each)
    user32.EnumWindows(callback, 0)
    return [hwnd for hwnd in found if hwnd]


def window_title(hwnd: int) -> str:
    """The title of a window ("" when it has none or is gone)."""
    if not WINDOWS or not hwnd:
        return ""
    user32 = _user32()
    length = user32.GetWindowTextLengthW(hwnd)
    if length <= 0:
        return ""
    text = ctypes.create_unicode_buffer(length + 1)
    user32.GetWindowTextW(hwnd, text, length + 1)
    return text.value


WM_SYSCOMMAND = 0x0112
SC_CLOSE = 0xF060


def close_window(hwnd: int) -> bool:
    """Asks a window to close as its own close button does (PostMessageW WM_SYSCOMMAND, SC_CLOSE): the program ends
    by itself and saves what it saves on the way out. It does not wait. False when the window is gone."""
    if not WINDOWS or not hwnd:
        return False
    user32 = _user32()
    if not user32.IsWindow(hwnd):
        return False
    return bool(user32.PostMessageW(hwnd, WM_SYSCOMMAND, SC_CLOSE, 0))


class ProcessHandle:
    """An open handle of a process (SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION): while it is held, Windows does
    not give the process's id to another process, so alive() always means that process, and a kill by its id made
    while alive() is true reaches that process (not one that took its number after it ended)."""

    def __init__(self, handle: int, pid: int):
        self.handle = handle
        self.pid = pid
        self._lock = threading.Lock()

    def alive(self) -> bool:
        with self._lock:
            if not self.handle:
                return False
            return _kernel32().WaitForSingleObject(self.handle, 0) == 0x102     # WAIT_TIMEOUT: not ended

    def close(self) -> None:
        with self._lock:
            handle, self.handle = self.handle, 0
        if handle:
            _kernel32().CloseHandle(handle)


def open_process(pid: int) -> ProcessHandle | None:
    """A handle that pins the process `pid` (ProcessHandle); None where it cannot be opened (gone, not ours to open,
    not Windows). Close it with .close()."""
    if not WINDOWS or not isinstance(pid, int) or isinstance(pid, bool) or pid <= 0:
        return None
    synchronize, query_limited = 0x00100000, 0x1000
    handle = _kernel32().OpenProcess(synchronize | query_limited, False, pid)
    if not handle:
        return None
    pinned = ProcessHandle(handle, pid)
    if not pinned.alive():      # it ended between the question and the handle: nothing to pin
        pinned.close()
        return None
    return pinned


class _BasicLimits(ctypes.Structure):
    _fields_ = [("PerProcessUserTimeLimit", ctypes.c_int64), ("PerJobUserTimeLimit", ctypes.c_int64),
                ("LimitFlags", ctypes.c_uint32), ("MinimumWorkingSetSize", ctypes.c_size_t),
                ("MaximumWorkingSetSize", ctypes.c_size_t), ("ActiveProcessLimit", ctypes.c_uint32),
                ("Affinity", ctypes.c_size_t), ("PriorityClass", ctypes.c_uint32),
                ("SchedulingClass", ctypes.c_uint32)]


class _IoCounters(ctypes.Structure):
    _fields_ = [(name, ctypes.c_uint64) for name in ("ReadOperationCount", "WriteOperationCount",
                                                     "OtherOperationCount", "ReadTransferCount",
                                                     "WriteTransferCount", "OtherTransferCount")]


class _ExtendedLimits(ctypes.Structure):
    _fields_ = [("BasicLimitInformation", _BasicLimits), ("IoInfo", _IoCounters),
                ("ProcessMemoryLimit", ctypes.c_size_t), ("JobMemoryLimit", ctypes.c_size_t),
                ("PeakProcessMemoryUsed", ctypes.c_size_t), ("PeakJobMemoryUsed", ctypes.c_size_t)]


_child_job: list = []           # [handle] of the job object, made at the first child put into it
_child_job_lock = threading.Lock()


def _children_job() -> int | None:
    """The Windows job object of this launcher's helper children: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, so Windows ends
    every process in it when the launcher's process ends (its handle is closed with it), however it ends."""
    with _child_job_lock:
        if _child_job:
            return _child_job[0]
        from ctypes import wintypes
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel32.CreateJobObjectW.argtypes = [ctypes.c_void_p, wintypes.LPCWSTR]
        kernel32.CreateJobObjectW.restype = wintypes.HANDLE
        kernel32.SetInformationJobObject.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
        kernel32.SetInformationJobObject.restype = wintypes.BOOL
        job = kernel32.CreateJobObjectW(None, None)
        if not job:
            return None
        limits = _ExtendedLimits()
        limits.BasicLimitInformation.LimitFlags = 0x2000        # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        if not kernel32.SetInformationJobObject(job, 9, ctypes.byref(limits), ctypes.sizeof(limits)):
            _kernel32().CloseHandle(job)
            return None
        _child_job.append(job)
        return job


def kill_with_launcher(process) -> bool:
    """Puts a child process (subprocess.Popen) into the job object that ends with this launcher (_children_job): a
    tool's command (run_process: a build, the DLSS download, a dry run) or the nvidia-smi sampler never outlives the
    launcher, even when its console window is closed. What the child starts afterwards is in the job as well. Never
    for the game: only the runner starts it (core.spawn), and it must outlive the launcher. False where it could not
    be done (not Windows, an older Windows without nested jobs): the child then ends as before, by stop() or cancel."""
    if not WINDOWS or process is None:
        return False
    try:
        job = _children_job()
        if not job:
            return False
        from ctypes import wintypes
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel32.AssignProcessToJobObject.argtypes = [wintypes.HANDLE, wintypes.HANDLE]
        kernel32.AssignProcessToJobObject.restype = wintypes.BOOL
        handle = getattr(process, "_handle", None)    # Popen's own handle of the child (Windows)
        if handle is None:
            return False
        return bool(kernel32.AssignProcessToJobObject(job, int(handle)))
    except (OSError, ValueError, AttributeError, ctypes.ArgumentError):
        return False


def process_alive(pid: int) -> bool:
    """Whether a process of that id runs now."""
    if not isinstance(pid, int) or isinstance(pid, bool) or pid <= 0:
        return False
    if not WINDOWS:
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return False
        except PermissionError:
            return True
        except OSError:
            return False
        return True
    kernel32 = _kernel32()
    synchronize, query_limited = 0x00100000, 0x1000
    handle = kernel32.OpenProcess(synchronize | query_limited, False, pid)
    if not handle:
        return ctypes.get_last_error() == 5     # access denied: it is there, and not ours to open
    try:
        return kernel32.WaitForSingleObject(handle, 0) == 0x102     # WAIT_TIMEOUT: not ended
    finally:
        kernel32.CloseHandle(handle)


def disk_usage(path: str) -> dict | None:
    """The drive `path` is on, in MiB: {path, total_mb, free_mb, used_mb}, asked of the nearest folder that exists
    (a data folder not made yet still has a drive). None when there is no such drive."""
    probe = os.path.abspath(path)
    while True:
        try:
            usage = shutil.disk_usage(probe)
            break
        except OSError:
            parent = os.path.dirname(probe)
            if parent == probe:
                return None
            probe = parent
    mib = 1024 * 1024
    return {"path": probe, "total_mb": usage.total // mib, "free_mb": usage.free // mib,
            "used_mb": (usage.total - usage.free) // mib}
