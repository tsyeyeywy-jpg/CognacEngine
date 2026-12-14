"""VICTORA Engine Launcher backend: the Shader Center, page «Шейдеры» (owner: SHADERS; package SC-L2 of the Shader
Center plan).

Every number it gives comes from a file the runtime wrote on this PC, from the launcher's own scan of the cache or
from a hardware sample. Where there is none it says why (Russian, in "why_of"), never a 0 made up. It reads, each
cached by its mtime and size and at most 64 KB (the shapes are tests/fixtures/shader_center/*.json):

    <cache>\\status\\shaders.json     the translation stage (SC-1): total, looked, hits, translated, failed, by_stage
    <cache>\\status\\plan.json        the readiness plan (SC-6): identity, exe, set, by_kind, families, derived,
                                      unsupported_stages, estimate, held
    <cache>\\status\\warm.json        the pipeline build (SC-7): state, why, todo, done, rates, left_s, processes,
                                      commit_left_mb, disk, parts
    <cache>\\status\\check.json       the integrity check (SC-9): groups, deep
    <cache>\\pipelines\\host-pipelines.meta.json   the main library's envelope (SC-5): bytes, driver, adapter, sdk

and, in GET /api/shaders/overview only (never in state()): one scandir of <cache>\\pipelines\\warm-parts for the
parts' sizes, the line count of the drawn list (early-pipelines.txt) and the translation and DXCache sizes of the
Tools page's last cache scan (maintenance.json "cache"). The cache folder is core.cache_dir(settings).

The plan's totals are the sums over its five kinds (by_kind: vs_ps, ms_ps, ms, cs, vs) plus "derived" (the draw-time
variants SC-4 books), which is counted apart from the kinds; "families" (screen, rt) are parts of the kinds.

It writes only <cache>\\status\\warm-control.json {v: 1, request: run|pause|cancel, jobs?, until_unix?} (SC-7's
control file, written whole by common.write_json_file) and its own <settings>\\shaders.json: the session of the last
preparation {mode, rt, jobs, priority, until_minutes, started, ended, totals, done, ended_how, ...}, so that an
interrupted one can be offered again, and the hashes of the start commands the plans were made under ("commands").

Routes:
    GET  /api/shaders/overview      the identity now and the plan's, the stale reasons, the four status files with
                                    their summaries, the library, the sizes, the resources, the governor, the session
    GET  /api/shaders/gate          gate(ctx) (CONTRACT.md)
    GET  /api/shaders/runs          the run history reduced to the comparison columns (and SC-8's pipeline fields)
    POST /api/shaders/plan {}       jobs that run config.play_command(ctx, prepare_only=True, cache_action=...)
    POST /api/shaders/check {deep}  through common.run_process; 503 while play_command has no cache_action
    POST /api/shaders/repair {confirm}, /prune {confirm}     the same, 400 without confirm
    POST /api/shaders/prepare {mode, rt, jobs, priority, until_minutes}   a -PrepareOnly start through the runner
    POST /api/shaders/pause, /resume, /cancel {}, /jobs {n}   control(ctx, request, jobs)

The governor (start/stop: a thread, once a second, acting only while a preparation runs) reads commit, RAM, the GPU's
temperature and the free space of the cache's drive and of the driver cache's drive, and acts only through the control
file (fewer processes, a pause, a resume) and a drain (cancel). It never touches the page file, the driver, power
settings or other processes. Standard library only; runs under `python -I`.
"""
from __future__ import annotations

import hashlib
import importlib.util
import inspect
import json
import math
import os
import sys
import threading
import time
import traceback
import weakref


def _common():
    """backend/common.py under the one name every module shares (`python -I` leaves this folder off sys.path)."""
    module = sys.modules.get("victora_common")
    if module is None:
        path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "common.py")
        spec = importlib.util.spec_from_file_location("victora_common", path)
        module = importlib.util.module_from_spec(spec)
        sys.modules["victora_common"] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            sys.modules.pop("victora_common", None)
            raise
    return module


common = _common()
ApiError = common.ApiError
Msg, tr, pl = common.Msg, common.tr, common.pl

TOPIC = "shaders"                                   # the event topic of this module (CONTRACT.md "Events")
GATE_KEYS = ("ready", "needed", "percent", "checked_unix", "stale", "profile")
STALE_REASONS = ("driver", "runtime", "profile", "settings")     # the words gate()["stale"] may hold
CONTROL_REQUESTS = ("pause", "resume", "cancel", "jobs")
JOBS_MIN, JOBS_MAX = 1, 14                          # processes of the pipeline build a page may ask for
MODES = ("precompile", "full")
PRIORITIES = ("idle", "below-normal")
UNTIL_MAX_MINUTES = 24 * 60

STATUS_NAMES = ("shaders", "plan", "warm", "check")
STATUS_MAX_BYTES = 64 * 1024                        # a status file is counts only; a bigger one is not the runtime's
RACY_SECONDS = 2.0                                  # a file changed this recently is read again next time, not kept
CONTROL_FILE = "warm-control.json"
SESSION_FILE = "shaders"                            # <settings>\shaders.json
MAINTENANCE_FILE = "maintenance.json"               # the Tools page's last results (its "cache" scan)
FRESH_S = 10.0                                      # a status not rewritten for this long is not a running process's
WARM_ACTIVE = ("planning", "running", "pausing", "paused", "cancelling")
WARM_ENDED = ("done", "done-budget", "cancelled", "failed", "refused")
KINDS = ("vs_ps", "ms_ps", "ms", "cs", "vs")
STAGES = ("vertex", "pixel", "compute", "mesh", "other")
PLAN_COUNTS = ("recorded", "needed", "ready", "todo", "refused", "crashed", "unlisted", "no_translation")
PREPARE_STAGES = ("shaders", "pipelines")           # a play start's stages that are a preparation
CANCEL_WAIT_S = 200.0                               # a cancel's drain is waited for this long before the runner stops
TICK_S = 1.0
COMMANDS_KEPT = 8
EXE_MTIME_SLACK_S = 2.0
LIST_MAX_BYTES = 16 * 1024 * 1024
ARGV_TTL_S = 2.0
NBSP = " "

# Words of a start's command that change neither the translation nor the pipelines' names: left out of its hash, so
# that a play start, a -PrepareOnly start and a cache action of the same options hash alike.
ARGV_FLAGS_IGNORED = frozenset({"-prepareonly", "-noprecompile", "-capture", "-measure", "-skipmemorycheck"})
ARGV_PAIRS_IGNORED = frozenset({"-precompile", "-warmjobs", "-warmpriority", "-warmuntil", "-cacheaction"})

# action -> (job name, job title, what a refusal says is asked)
CACHE_ACTIONS = {
    "plan": ("shaders-plan", Msg('Readiness check'), Msg('check readiness')),
    "check": ("shaders-check", Msg('Cache integrity check'), Msg('check the cache')),
    "deep-check": ("shaders-check", Msg('Deep cache check'), Msg('check the cache')),
    "repair": ("shaders-repair", Msg('Cache repair'), Msg('repair the cache')),
    "prune": ("shaders-prune", Msg('Freeing space in the cache'), Msg('free space in the cache')),
}
JOB_PREFIX = "shaders-"

CACHE_ACTION_NOT_YET = Msg('The cache check will appear with an update of the launch script and the "Graphics" section.')
FULL_NOT_YET = (Msg('Full preparation will appear with an update of the "Graphics" section and the launch script: now the preparation builds only the pipelines of previous launches (the "Shader precompilation" mode).'))
RT_NOT_YET = (Msg('The profile with ray tracing cannot yet be prepared in a separate pass: the "Graphics" section\'s launch command cannot yet add -RayTracing for preparation only. Clear the checkbox, or turn on ray tracing on the "Graphics" page and prepare that profile.'))
NOT_PREPARING = Msg('Shader preparation is not running: there is nothing to pause, continue or stop.')
CANCEL_PENDING = Msg('The preparation is already stopping: the processes are finishing the current pipelines. Wait for it to end.')
DRAINING = Msg('The preparation is stopping: the processes finish the current pipelines and write their parts.')
TRANSLATING = (Msg('Shader translation cannot be paused: it can be stopped — what is translated is saved at once and is not translated again.'))
NO_CONTROL = (Msg('The pipeline build can be managed from here after a runtime update: this build of it does not write the status\\warm.json report and does not read the control file.'))
NO_STATUS = (Msg("the runtime has not written reports to the cache's status folder yet: they will appear after shader preparation or a readiness check with the updated runtime"))
MISSING_WHY = {
    "shaders": Msg('no translation report yet: the runtime writes it (status\\shaders.json) while preparing shaders'),
    "plan": Msg('will appear after the readiness check (status\\plan.json)'),
    "warm": Msg('there has been no pipeline build with a report (status\\warm.json) yet'),
    "check": Msg('the integrity check has not run yet (status\\check.json)'),
}
SIZES_WHY = (Msg('translation and driver cache sizes come from the cache check on the "Tools" page: press "Check cache" there'))
LIBRARY_WHY = Msg('there is no pipeline library yet: the runtime saves it at the end of the game')
LIBRARY_FILE_WHY = (Msg('there is no pipeline library file (host-pipelines.bin): only its description is left (host-pipelines.meta.json)'))
META_WHY = Msg('the runtime does not write the library description yet (host-pipelines.meta.json)')
DXCACHE_NONE_WHY = Msg('there is no driver cache folder (NVIDIA\\DXCache) on this PC')
DXCACHE_UNMEASURED_WHY = Msg('the cache check on the "Tools" page did not measure the driver cache: check the cache again')
SESSION_PARTS_WHY = Msg('no session parts: the game has not saved them yet (a runtime with session parts is needed)')
PARTS_WHY = Msg('no preparation parts yet: the pipeline build with the updated runtime writes them')
DRAWN_WHY = Msg('no list of drawn pipelines yet: a game launch writes it')
RESUMED = Msg("The preparation continues: memory, drives and temperature are within the launcher's thresholds again.")


# ---------------------------------------------------------------- small helpers

def _num(value: object) -> float | int | None:
    """A finite number (not a bool), else None."""
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    return value if math.isfinite(value) else None


def _dict(value: object) -> dict:
    return value if isinstance(value, dict) else {}


def _text(value: object) -> str | None:
    return value.strip() if isinstance(value, str) and value.strip() else None


def _sum(*values: object) -> float | int | None:
    """The sum of the values that are numbers; None when none is (a missing count is not 0)."""
    found = [v for v in (_num(value) for value in values) if v is not None]
    return sum(found) if found else None


def _percent(part: object, whole: object) -> float | None:
    """part / whole in percent, floored to a tenth (99.96 is not 100); None without both or with whole 0."""
    part, whole = _num(part), _num(whole)
    if part is None or whole is None or whole <= 0:
        return None
    return math.floor(1000.0 * min(part, whole) / whole) / 10.0


def number(value: float, digits: int = 0) -> str:
    """1234.5 -> "1,234.5" in English, "1 234,5" in Russian, as format.js num() writes it."""
    text = f"{abs(value):,.{max(0, digits)}f}" if common.language() != "ru" else f"{abs(value):,.{max(0, digits)}f}".replace(",", NBSP).replace(".", ",")
    return ("−" if value < 0 and round(abs(value), digits) != 0 else "") + text


def plural(count, one: str, few: str, many: str) -> str:
    """The form of a word that goes with `count` in the current language: plural(5, *pl("file|files"))."""
    return common.plural(count, one, few, many)


def gb_text(mb: float) -> str:
    """MiB as "6,8 ГБ"."""
    return tr('{0}{1}GB', (number(mb / 1024.0, 1)), (NBSP))


def _try(fn, default=None):
    """fn() or `default` when it raises (another module's function: its failure is not this route's error)."""
    try:
        return fn()
    except ApiError:
        return default
    except Exception:   # noqa: BLE001 (another agent's module: whatever it raises)
        traceback.print_exc()
        return default


def _accepts(fn, name: str) -> bool:
    """Whether fn takes the keyword `name` (by name or through **kwargs)."""
    try:
        parameters = inspect.signature(fn).parameters.values()
    except (TypeError, ValueError):
        return False
    for parameter in parameters:
        if parameter.kind is inspect.Parameter.VAR_KEYWORD:
            return True
        if parameter.name == name and parameter.kind in (inspect.Parameter.POSITIONAL_OR_KEYWORD,
                                                         inspect.Parameter.KEYWORD_ONLY):
            return True
    return False


def _module(ctx, name: str, what: str):
    """Another backend module, or ApiError (503) that says it did not load."""
    module = ctx.module(name)
    if module is None:
        reason = ctx.module_errors.get(name, Msg('not loaded'))
        raise ApiError(tr('The "{0}" section did not load ({1}).', (what), (reason)), status=503)
    return module


def command_hash(argv: object) -> str | None:
    """The first 16 hex digits of SHA-256 over a start's command, without the words that change neither the
    translation nor the pipelines (ARGV_*_IGNORED); None for no command."""
    if not isinstance(argv, (list, tuple)) or not argv:
        return None
    kept, skip = [], False
    for word in (str(w) for w in argv):
        if skip:
            skip = False
            continue
        low = word.lower()
        if low in ARGV_PAIRS_IGNORED:
            skip = True
            continue
        if low not in ARGV_FLAGS_IGNORED:
            kept.append(word)
    return hashlib.sha256("\x1f".join(kept).encode("utf-8")).hexdigest()[:16]


def _has_pair(argv: object, name: str, value: str | None = None) -> bool:
    """Whether the command carries the switch `name` (followed by `value`, when given)."""
    words = [str(w) for w in argv] if isinstance(argv, (list, tuple)) else []
    for index, word in enumerate(words):
        if word.lower() == name.lower():
            if value is None:
                return True
            if index + 1 < len(words) and words[index + 1].lower() == value.lower():
                return True
    return False


# ---------------------------------------------------------------- per-launcher state

class _State:
    def __init__(self):
        self.lock = threading.RLock()
        self.files: dict = {}               # normcase(path) -> ((mtime_ns, size), data, why-code)
        self.argv: tuple = (0.0, None)      # (monotonic time, hash) of the command now
        self.thread: threading.Thread | None = None
        self.stopping = threading.Event()
        self.measure = None                 # tests put their own sample in; None: measure()
        self.prep: dict | None = None       # the preparation the watcher saw last
        self.governor: Governor | None = None
        self.view = {"state": "idle", "why": None, "jobs_allowed": None}
        self.view_key: tuple | None = None
        self.applied: tuple | None = None   # (request, jobs) the governor wrote last
        self.user_paused = False
        self.user_jobs: int | None = None
        self.cancelling = False
        self.drain: threading.Thread | None = None     # the thread that stops a -PrepareOnly start after its drain
        self.no_control_said = False
        self.own_write = 0.0                # when this launcher last wrote the control file
        self.writes = 0                     # how many times it wrote it (the watcher's reset yields to a newer write)


_states: "weakref.WeakKeyDictionary" = weakref.WeakKeyDictionary()
_states_lock = threading.Lock()


def _st(ctx) -> _State:
    with _states_lock:
        state = _states.get(ctx)
        if state is None:
            state = _states[ctx] = _State()
        return state


# ---------------------------------------------------------------- the files

def _victoria_runtime(ctx) -> dict | None:
    runtimes = ctx.module("runtimes")
    record = runtimes.active(ctx) if runtimes is not None else None
    return record if record and record.get("adapter") == "victoria-package" else None


def cache_folder(ctx) -> str:
    runtime = _victoria_runtime(ctx)
    return os.path.join(runtime["path"], "cache") if runtime else ctx.core.cache_dir(ctx.settings())


def status_folder(ctx) -> str:
    return os.path.join(cache_folder(ctx), "status")


def control_path(ctx) -> str:
    return os.path.join(status_folder(ctx), CONTROL_FILE)


def dxcache_folder(ctx) -> str:
    """NVIDIA's own shader cache (information only: the launcher never touches it)."""
    return os.path.join(ctx.core.local_data_dir(), "NVIDIA", "DXCache")


def read_small_json(st: _State, path: str, limit: int = STATUS_MAX_BYTES) -> tuple[dict | None, str | None]:
    """(the JSON object in `path`, None) or (None, why): "missing", "big", "unreadable", "not-json", "not-object".
    Cached by mtime and size; nothing is ever renamed or written (the runtime's files are not the launcher's)."""
    try:
        info = os.stat(path)
    except (FileNotFoundError, NotADirectoryError):
        with st.lock:
            st.files.pop(os.path.normcase(path), None)
        return None, "missing"
    except OSError:
        return None, "unreadable"
    # The file id is in the signature too: the runtime replaces its status files whole (os.replace / MoveFileEx), so a
    # rewrite of the same size within one tick of the file system's clock still has a new id. And a file changed under
    # two seconds ago is read but not kept (the "racy file" rule): its next rewrite may carry the same time.
    key, signature = os.path.normcase(path), (info.st_mtime_ns, info.st_size, getattr(info, "st_ino", 0))
    with st.lock:
        hit = st.files.get(key)
        if hit is not None and hit[0] == signature:
            return hit[1], hit[2]
    if info.st_size > limit:
        result: tuple = (None, "big")
    else:
        try:
            with open(path, "rb") as f:
                raw = f.read(limit + 1)
        except OSError:
            return None, "unreadable"       # (not cached: a file being replaced at this moment reads next time)
        try:
            data = json.loads(raw.decode("utf-8-sig"))
        except (UnicodeDecodeError, ValueError):
            result = (None, "not-json")
        else:
            result = (data, None) if isinstance(data, dict) else (None, "not-object")
    if time.time() - info.st_mtime >= RACY_SECONDS:
        with st.lock:
            st.files[key] = (signature, result[0], result[1])
    return result


def _why_text(name: str, code: str) -> str:
    if code == "missing":
        return MISSING_WHY.get(name, tr('file {0} is missing', (name)))
    where = f"status\\{name}.json"
    return {"big": tr('file {0} is larger than 64 KB: it is not a runtime report', (where)),
            "unreadable": tr('file {0} cannot be read now', (where)),
            "not-json": tr('file {0} cannot be read as a runtime report', (where)),
            "not-object": tr('file {0} cannot be read as a runtime report', (where))}.get(code, tr('file {0} cannot be read', (where)))


def read_status(ctx, name: str) -> tuple[dict | None, str | None]:
    """(<cache>\\status\\<name>.json, None) or (None, why in Russian)."""
    data, code = read_small_json(_st(ctx), os.path.join(status_folder(ctx), name + ".json"))
    return data, (None if data is not None else _why_text(name, code))


def read_control(ctx) -> dict | None:
    data, _code = read_small_json(_st(ctx), control_path(ctx))
    return data


def write_control(ctx, request: str, jobs: int | None = None, keep_until: bool = True,
                  until_unix: float | None = None) -> dict:
    """Writes the control file whole: {v: 1, request: run|pause|cancel, jobs?, until_unix?}. The deadline of the
    file there is kept unless `keep_until` is False or a new one is given."""
    data: dict = {"v": 1, "request": request}
    if jobs is not None:
        data["jobs"] = int(jobs)
    if until_unix is not None:
        data["until_unix"] = int(until_unix)
    elif keep_until:
        old = _num(_dict(read_control(ctx)).get("until_unix"))
        if old is not None:
            data["until_unix"] = int(old)
    common.write_json_file(control_path(ctx), data)
    st = _st(ctx)
    with st.lock:
        st.own_write = time.time()
        st.writes += 1
    return data


def _fresh(updated: object, now: float | None = None) -> bool:
    updated = _num(updated)
    now = time.time() if now is None else now
    return updated is not None and -5.0 <= now - updated < FRESH_S


def warm_live(warm: dict | None, now: float | None = None) -> bool:
    """Whether warm.json is a running warm's: an active state, rewritten in the last 10 s, its process alive."""
    if not isinstance(warm, dict) or warm.get("state") not in WARM_ACTIVE or not _fresh(warm.get("updated_unix"), now):
        return False
    pid = warm.get("pid")
    return not isinstance(pid, int) or isinstance(pid, bool) or common.process_alive(pid)


# ---------------------------------------------------------------- summaries (pure)

def plan_sums(plan: dict | None) -> dict | None:
    """The plan's counts summed over the five kinds and the derived pipelines; None without any."""
    if not isinstance(plan, dict):
        return None
    by_kind = _dict(plan.get("by_kind"))
    rows = [by_kind[kind] for kind in KINDS if isinstance(by_kind.get(kind), dict)]
    if isinstance(plan.get("derived"), dict):
        rows.append(plan["derived"])
    if not rows:
        return None
    return {key: _sum(*(row.get(key) for row in rows)) for key in PLAN_COUNTS}


def plan_summary(plan: dict | None) -> dict | None:
    if not isinstance(plan, dict):
        return None
    sums = plan_sums(plan) or {key: None for key in PLAN_COUNTS}
    identity = _dict(plan.get("identity"))
    estimate = _dict(plan.get("estimate"))
    return {"at": _num(plan.get("at")), "set": _text(plan.get("set")), **sums,
            "percent": _percent(sums.get("ready"), sums.get("needed")),
            "left_s": _num(estimate.get("seconds")), "left_basis": _text(estimate.get("basis")),
            "driver": _text(identity.get("driver_dotted")) or _text(identity.get("driver")),
            "t16": _text(identity.get("t16")), "profile": profile_of(identity.get("profile"))}


def shaders_summary(status: dict | None, now: float | None = None) -> dict | None:
    if not isinstance(status, dict):
        return None
    state = _text(status.get("state"))
    return {"state": state, "active": state == "running" and _fresh(status.get("updated_unix"), now),
            "total": _num(status.get("total")), "looked": _num(status.get("looked")),
            "unique": _num(status.get("unique")), "hits": _num(status.get("hits")),
            "translated": _num(status.get("translated")), "failed": _num(status.get("failed")),
            "cached": _sum(status.get("hits"), status.get("translated")),
            "percent": _percent(status.get("looked"), status.get("total")),
            "rate_per_s": _num(status.get("rate_per_s")), "left_s": _num(status.get("left_s")),
            "updated_unix": _num(status.get("updated_unix")), "translation_id": _text(status.get("translation_id"))}


def warm_summary(warm: dict | None, now: float | None = None) -> dict | None:
    if not isinstance(warm, dict):
        return None
    done = _dict(warm.get("done"))
    plan = _dict(warm.get("plan"))
    todo = _num(warm.get("todo"))
    if todo is None:
        todo = _num(plan.get("todo"))
    made = _sum(done.get("made"), done.get("refused"), done.get("crashed"), done.get("hung"))
    live = warm_live(warm, now)
    state = _text(warm.get("state"))
    processes = _dict(warm.get("processes"))
    return {"state": state, "why": _text(warm.get("why")), "set": _text(warm.get("set")), "active": live,
            "gone": state in WARM_ACTIVE and not live,        # an active state no running warm writes any more
            "todo": todo, "done": made, "made": _num(done.get("made")), "refused": _num(done.get("refused")),
            "crashed": _num(done.get("crashed")), "hung": _num(done.get("hung")),
            "outside_part": _num(done.get("outside_part")), "percent": _percent(made, todo),
            "rate_30s": _num(warm.get("rate_30s")), "rate_session": _num(warm.get("rate_session")),
            "left_s": _num(warm.get("left_s")), "left_basis": _text(warm.get("left_basis")),
            "processes": {key: processes.get(key) for key in ("running", "allowed", "asked", "limited_by")},
            "started_unix": _num(warm.get("started_unix")), "updated_unix": _num(warm.get("updated_unix")),
            "elapsed_s": _num(warm.get("elapsed_s"))}


def check_summary(check: dict | None) -> dict | None:
    if not isinstance(check, dict):
        return None
    groups = [group for group in _dict(check.get("groups")).values() if isinstance(group, dict)]
    out = {"at": _num(check.get("at"))}
    for key in ("files", "bytes", "ok", "damaged", "outdated", "torn_bytes"):
        out[key] = _sum(*(group.get(key) for group in groups))
    deep = check.get("deep")
    out["deep"] = {key: _num(deep.get(key)) for key in ("loaded", "failed", "files_that_removed_the_device")} \
        if isinstance(deep, dict) else None
    return out


# ---------------------------------------------------------------- identity and staleness

def console_of(value: object) -> str | None:
    """"series-s" / "series-x" from the ways a file may say it ("series-s", "s", "SeriesS")."""
    text = _text(value)
    if text is None:
        return None
    text = text.lower().replace("_", "-").replace(" ", "-")
    if text in ("series-s", "s", "seriess", "xbox-series-s", "scarlett-s"):
        return "series-s"
    if text in ("series-x", "x", "seriesx", "xbox-series-x", "scarlett-x"):
        return "series-x"
    return text


def profile_of(value: object) -> dict | None:
    """{console, ray_tracing} of a plan's profile ({console, rt}) or of config.describe; None when it has neither."""
    data = _dict(value)
    console = console_of(data.get("console"))
    rt = data.get("ray_tracing", data.get("rt"))
    rt = rt if isinstance(rt, bool) else None
    if console is None and rt is None:
        return None
    return {"console": console, "ray_tracing": rt}


def driver_text(core, version: object) -> str | None:
    """NVIDIA's own number of a driver ("610.88") from Windows' ("32.0.16.1088") or nvidia-smi's; the text itself
    where it is neither (core.nvidia_driver)."""
    text = _text(version)
    if text is None:
        return None
    return core.nvidia_driver(text) if text.count(".") == 3 else text


def _facts(ctx, wait: bool) -> dict | None:
    hardware = ctx.module("hardware")
    if hardware is None:
        return None
    if wait:
        facts = _try(lambda: hardware.facts(ctx))
    else:                       # cached only: hardware.state never reads the PC
        facts = _dict(_try(lambda: hardware.state(ctx))).get("facts")
    return facts if isinstance(facts, dict) else None


def card_now(ctx, wait: bool = False) -> tuple[str | None, str | None]:
    """(the card's name, its driver as NVIDIA numbers it): nvidia-smi's first, else the main card's."""
    facts = _facts(ctx, wait)
    if facts is None:
        return None, None
    nvidia = _dict(facts.get("nvidia"))
    card = _dict(_try(lambda: ctx.core.main_card(facts), {}))
    name = _text(nvidia.get("name")) or _text(card.get("name"))
    driver = (driver_text(ctx.core, nvidia.get("driver")) or driver_text(ctx.core, card.get("driver_nvidia"))
              or driver_text(ctx.core, card.get("driver")))
    return name, driver


def _describe(ctx) -> dict | None:
    config = ctx.module("config")
    if config is None:
        return None
    found = _try(lambda: config.describe(ctx))
    return found if isinstance(found, dict) else None


def exe_now(ctx, describe: dict | None) -> dict | None:
    """{build, size, mtime} of the leonida.exe a start runs (d3d12\\target\\<diag|play>); None when it is not built."""
    build = (describe or {}).get("build")
    build = build if build in ("diag", "play") else "diag"
    path = os.path.join(ctx.repo, "d3d12", "target", build, "leonida.exe")
    try:
        info = os.stat(path)
    except OSError:
        return None
    return {"build": build, "size": info.st_size, "mtime": round(info.st_mtime, 3)}


def argv_hash_now(ctx) -> str | None:
    """The hash of the command a start would run now (command_hash); None without one. Kept 2 s.

    The -PrepareOnly command is asked first: a play command makes config note the options of a start about to begin.
    Where it is refused (Quick launch takes no preparation) the play command is hashed instead: the two differ only
    by words command_hash leaves out (-PrepareOnly, -NoPrecompile, -Capture, -Measure, the -Precompile pair), so a
    plan's hash compares in every launch mode."""
    st = _st(ctx)
    with st.lock:
        at, value = st.argv
        if at and time.monotonic() - at < ARGV_TTL_S:
            return value
    config = ctx.module("config")
    value = None
    if config is not None:
        def build():
            try:
                return config.play_command(ctx, prepare_only=True)
            except ApiError:
                return config.play_command(ctx)
        value = command_hash(_try(build))
    with st.lock:
        st.argv = (time.monotonic(), value)
    return value


def identity_now(ctx, wait: bool = False, describe: dict | None = None) -> dict:
    describe = describe if describe is not None else _describe(ctx)
    gpu, driver = card_now(ctx, wait)
    return {"gpu": gpu, "driver": driver, "exe": exe_now(ctx, describe), "profile": profile_of(describe),
            "argv_hash": argv_hash_now(ctx)}


def _session(ctx) -> dict:
    data = ctx.read_json(SESSION_FILE, {})
    return data if isinstance(data, dict) else {}


def remember_command(ctx, argv: object, at: float, source: str) -> None:
    """Notes the hash of a start's command and when it began: a plan written after `at` was made under it."""
    value = command_hash(argv)
    if value is None:
        return

    def change(data: dict) -> dict:
        commands = [c for c in data.get("commands", []) if isinstance(c, dict) and _num(c.get("at")) is not None]
        if not any(c.get("hash") == value and abs(c["at"] - at) < 1 for c in commands):
            commands.append({"hash": value, "at": round(at, 3), "source": source})
        commands.sort(key=lambda c: c["at"])
        data["commands"] = commands[-COMMANDS_KEPT:]
        return data

    ctx.update_json(SESSION_FILE, {}, change)


def plan_command_hash(ctx, plan_at: object) -> str | None:
    """The hash of the command the plan of `plan_at` was made under: the newest one noted before it (5 s slack)."""
    plan_at = _num(plan_at)
    if plan_at is None:
        return None
    best = None
    for item in _session(ctx).get("commands", []):
        at = _num(_dict(item).get("at"))
        if at is not None and at <= plan_at + 5 and (best is None or at > best[0]):
            best = (at, _text(item.get("hash")))
    return best[1] if best else None


def plan_identity(ctx, plan: dict | None) -> dict | None:
    if not isinstance(plan, dict):
        return None
    identity = _dict(plan.get("identity"))
    exe = _dict(plan.get("exe"))
    return {"driver": driver_text(ctx.core, identity.get("driver_dotted") or identity.get("driver")),
            "adapter": identity.get("adapter"), "exe": {"size": _num(exe.get("size")), "mtime": _num(exe.get("mtime"))}
            if exe else None, "profile": profile_of(identity.get("profile")), "t16": _text(identity.get("t16")),
            "q16": _text(identity.get("q16")), "places_id": identity.get("places_id"),
            "places_len": _num(identity.get("places_len")), "at": _num(plan.get("at")),
            "argv_hash": plan_command_hash(ctx, plan.get("at"))}


def stale_reasons(now: dict, then: dict | None) -> list[str]:
    """Why a plan may no longer hold, from the identity now and the plan's (both as identity_now / plan_identity
    give them). A part that either side does not know is never called stale."""
    if not then:
        return []
    out = []
    if now.get("driver") and then.get("driver") and now["driver"] != then["driver"]:
        out.append("driver")
    exe_a, exe_b = now.get("exe") or {}, then.get("exe") or {}
    if _num(exe_a.get("size")) is not None and _num(exe_b.get("size")) is not None:
        moved = _num(exe_a.get("mtime")) is not None and _num(exe_b.get("mtime")) is not None and \
            abs(exe_a["mtime"] - exe_b["mtime"]) > EXE_MTIME_SLACK_S
        if exe_a["size"] != exe_b["size"] or moved:
            out.append("runtime")
    a, b = now.get("profile") or {}, then.get("profile") or {}
    if (a.get("console") and b.get("console") and a["console"] != b["console"]) or \
            (isinstance(a.get("ray_tracing"), bool) and isinstance(b.get("ray_tracing"), bool)
             and a["ray_tracing"] != b["ray_tracing"]):
        out.append("profile")
    if now.get("argv_hash") and then.get("argv_hash") and now["argv_hash"] != then["argv_hash"]:
        out.append("settings")
    return out


# ---------------------------------------------------------------- gate, state

def gate(ctx) -> dict:
    """How ready the pipelines of the next start are, from the last readiness check (CONTRACT.md): needed and
    ready summed over the plan's kinds and derived pipelines; None (never 0) when no check has run here."""
    plan, _why = read_status(ctx, "plan")
    if plan is None:
        return {"ready": None, "needed": None, "percent": None, "checked_unix": None, "stale": [], "profile": None,
                "todo": None, "set": None}
    sums = plan_sums(plan) or {}
    then = plan_identity(ctx, plan)
    return {"ready": sums.get("ready"), "needed": sums.get("needed"),
            "percent": _percent(sums.get("ready"), sums.get("needed")), "checked_unix": _num(plan.get("at")),
            "stale": stale_reasons(identity_now(ctx), then), "profile": then["profile"] if then else None,
            "todo": sums.get("todo"), "set": _text(plan.get("set"))}


def state(ctx) -> dict:
    """This module's part of GET /api/state: the four status files' summaries (cached reads), the stale reasons,
    the governor. Cheap: no walk, no PowerShell, no process started."""
    files = {name: read_status(ctx, name) for name in STATUS_NAMES}
    plan = files["plan"][0]
    available = any(data is not None for data, _why in files.values())
    stale = stale_reasons(identity_now(ctx), plan_identity(ctx, plan)) if plan is not None else []
    with _st(ctx).lock:
        governor = dict(_st(ctx).view)
    return {"available": available, "why": None if available else NO_STATUS,
            "plan_summary": plan_summary(plan), "warm_summary": warm_summary(files["warm"][0]),
            "shaders_summary": shaders_summary(files["shaders"][0]), "check_summary": check_summary(files["check"][0]),
            "stale": stale, "governor": governor}


# ---------------------------------------------------------------- the overview (a route: it may walk a little)

def _peek_json(path: str, limit: int = 4 * 1024 * 1024) -> dict | None:
    """Another module's JSON file, read without ever changing it; None when it is not a readable object."""
    try:
        with open(path, "rb") as f:
            raw = f.read(limit + 1)
        data = json.loads(raw.decode("utf-8-sig")) if len(raw) <= limit else None
    except (OSError, UnicodeDecodeError, ValueError):
        return None
    return data if isinstance(data, dict) else None


def _bytes_files(bytes_: object, files: object) -> dict | None:
    b, n = _num(bytes_), _num(files)
    return {"bytes": b, "files": n} if b is not None or n is not None else None


def parts_sizes(folder: str) -> tuple[dict | None, dict | None]:
    """({files, bytes} of the warm's parts, the same of the game's session parts) by one scandir of warm-parts;
    (None, None) when there is no such folder."""
    parts, session = {"files": 0, "bytes": 0}, {"files": 0, "bytes": 0}
    try:
        entries = list(os.scandir(os.path.join(folder, "pipelines", "warm-parts")))
    except OSError:
        return None, None
    for entry in entries:
        name = entry.name.lower()
        if not name.endswith(".bin"):
            continue                        # .tmp files of a write in progress are not parts
        try:
            if not entry.is_file(follow_symlinks=False):
                continue
            size = entry.stat(follow_symlinks=False).st_size
        except OSError:
            continue
        target = session if name.startswith("session-") else parts
        target["files"] += 1
        target["bytes"] += size
    return parts, session


def drawn_count(folder: str) -> int | None:
    """How many distinct pipelines past runs drew (pipelines\\early-pipelines.txt: one key a line); None without
    the list. The keys themselves are never kept or shown."""
    path = os.path.join(folder, "pipelines", "early-pipelines.txt")
    try:
        if os.path.getsize(path) > LIST_MAX_BYTES:
            return None
        with open(path, "rb") as f:
            lines = f.read().splitlines()
    except OSError:
        return None
    keys = {line.split()[0] for line in lines if line.strip() and not line.lstrip().startswith(b"#")}
    return len(keys)


def library_info(ctx, folder: str) -> tuple[dict | None, str | None]:
    """The main pipeline library: its envelope (host-pipelines.meta.json, SC-5) and the file's size and time."""
    meta, _code = read_small_json(_st(ctx), os.path.join(folder, "pipelines", "host-pipelines.meta.json"))
    try:
        info = os.stat(os.path.join(folder, "pipelines", "host-pipelines.bin"))
    except OSError:
        info = None
    if meta is None and info is None:
        return None, LIBRARY_WHY
    meta = meta or {}
    meta_bytes = _num(meta.get("bytes"))
    file_bytes = info.st_size if info is not None else None
    return {"driver": driver_text(ctx.core, meta.get("driver")), "adapter": meta.get("adapter"),
            "sdk": meta.get("sdk"), "bytes": meta_bytes if meta_bytes is not None else file_bytes,
            "file_bytes": file_bytes, "saved_unix": round(info.st_mtime, 3) if info is not None else None,
            "meta": bool(meta), "matches": (meta_bytes == file_bytes) if meta_bytes is not None and file_bytes
            is not None else None}, (None if meta else META_WHY)


def cache_sizes(ctx, folder: str, plan: dict | None) -> tuple[dict, dict]:
    """The cache's sizes for the page, and why the ones that are missing are."""
    why: dict = {}
    parts, session = parts_sizes(folder)
    try:
        info = os.stat(os.path.join(folder, "pipelines", "host-pipelines.bin"))
        library = {"files": 1, "bytes": info.st_size}
    except OSError:
        library = None
        why["library"] = (LIBRARY_FILE_WHY if os.path.isfile(os.path.join(folder, "pipelines",
                                                                           "host-pipelines.meta.json"))
                          else LIBRARY_WHY)
    sums = plan_sums(plan) or {}
    sizes = {"translations": None, "library": library, "parts": parts,
             "session_parts": session if session and session["files"] else None,
             "lists": {"created": sums.get("recorded"), "drawn": drawn_count(folder)},
             "dxcache": None, "scanned_unix": None}
    if parts is None:
        why["parts"] = PARTS_WHY
    if not sizes["session_parts"]:
        why["session_parts"] = SESSION_PARTS_WHY
    if sizes["lists"]["drawn"] is None:
        why["drawn"] = DRAWN_WHY
    scan = _dict(_dict(_peek_json(os.path.join(ctx.settings_dir, MAINTENANCE_FILE))).get("cache"))
    same = _text(scan.get("folder")) and os.path.normcase(os.path.abspath(scan["folder"])) == \
        os.path.normcase(os.path.abspath(folder))
    if same:
        shaders = _dict(_dict(scan.get("parts")).get("shaders"))
        sizes["translations"] = _bytes_files(shaders.get("bytes"), shaders.get("files"))
        dx = _dict(scan.get("dxcache"))
        sizes["dxcache"] = _bytes_files(dx.get("bytes"), dx.get("files")) if dx.get("exists") is not False else None
        sizes["scanned_unix"] = _num(scan.get("at"))
        if sizes["dxcache"] is None:
            why["dxcache"] = DXCACHE_NONE_WHY if dx.get("exists") is False else DXCACHE_UNMEASURED_WHY
    if sizes["translations"] is None:
        why["sizes"] = SIZES_WHY
    return sizes, why


def _disk(path: str) -> dict | None:
    usage = common.disk_usage(path)
    if usage is None:
        return None
    drive = os.path.splitdrive(usage["path"])[0] or usage["path"]
    return {"drive": drive, "free_mb": usage["free_mb"], "total_mb": usage["total_mb"]}


def overview(ctx) -> dict:
    """Everything the page shows, each part with why when it is missing."""
    now = time.time()
    folder = cache_folder(ctx)
    why: dict = {}
    files = {}
    for name in STATUS_NAMES:
        data, reason = read_status(ctx, name)
        files[name] = data
        if data is None:
            why[name] = reason
    if not os.path.isdir(os.path.join(folder, "status")):
        for name in STATUS_NAMES:
            why[name] = NO_STATUS
    available = any(data is not None for data in files.values())
    describe = _describe(ctx)
    now_identity = identity_now(ctx, wait=True, describe=describe)
    then = plan_identity(ctx, files["plan"])
    library, library_why = library_info(ctx, folder)
    if library_why:
        why["library"] = library_why
    sizes, sizes_why = cache_sizes(ctx, folder, files["plan"])
    why.update(sizes_why)
    hardware = ctx.module("hardware")
    sample = _try(hardware.latest) if hardware is not None else None
    resources = {"sample": sample if isinstance(sample, dict) else None, "memory": common.memory_status(),
                 "cache_disk": _disk(folder), "dxcache_disk": _disk(dxcache_folder(ctx))}
    if resources["sample"] is None:
        why["sample"] = Msg('no PC measurements yet') if hardware is not None else Msg('the "Monitoring" section did not load')
    st = _st(ctx)
    with st.lock:
        governor = dict(st.view)
    session = {key: value for key, value in _session(ctx).items() if key != "commands"} or None
    if session is not None and not session.get("started"):
        session = None
    return {
        "available": available, "why": None if available else NO_STATUS, "why_of": why, "read_unix": now,
        "cache_folder": folder,
        "identity": {"now": now_identity, "plan": then},
        "stale": stale_reasons(now_identity, then) if then else [],
        "plan": files["plan"], "plan_summary": plan_summary(files["plan"]),
        "shaders": files["shaders"], "shaders_summary": shaders_summary(files["shaders"], now),
        "warm": files["warm"], "warm_summary": warm_summary(files["warm"], now),
        "check": files["check"], "check_summary": check_summary(files["check"]),
        "library": library, "sizes": sizes, "resources": resources,
        "control": read_control(ctx), "governor": governor, "session": session,
        "preparing": preparing(ctx), "describe": {"console": (describe or {}).get("console"),
                                                  "ray_tracing": (describe or {}).get("ray_tracing"),
                                                  "build": (describe or {}).get("build")} if describe else None,
    }


# ---------------------------------------------------------------- the run comparison

RUN_SCENE_KEYS = ("frames", "seconds", "fps_average", "fps_median", "fps_1_percent_low", "fps_01_percent_low",
                  "frame_ms_median", "frame_ms_99th", "frames_of_250_ms_or_more", "frames_over_1_s")
RUN_PIPELINE_KEYS = ("queued", "made", "loaded", "waited_ms", "from_parts", "compiled", "compiled_ms",
                     "compiled_slow", "dropped_not_made", "library", "session", "places_check")


def _pick(value: object, keys: tuple) -> dict | None:
    data = _dict(value)
    picked = {key: data[key] for key in keys if key in data}
    return picked or None


def run_row(entry: dict) -> dict:
    """A history entry reduced to the columns of «До и после подготовки» (SC-8's pipeline fields included)."""
    describe = _dict(entry.get("describe"))
    lows = _dict(entry.get("memory_lows"))
    phases = _dict(entry.get("phases"))
    return {
        "id": entry.get("id"), "when": _num(entry.get("when")), "ended": _num(entry.get("ended")),
        "profile_id": entry.get("profile_id"), "profile_name": entry.get("profile_name"),
        "console": entry.get("console") or describe.get("console"),
        "describe": {key: describe.get(key) for key in ("console", "profile_name", "ray_tracing", "upscaler")
                     if key in describe} or None,
        "verdict": entry.get("verdict"), "tone": entry.get("tone"), "good": entry.get("good"),
        "prepared": entry.get("prepared") if isinstance(entry.get("prepared"), dict) else None,
        "scene": _pick(entry.get("scene"), RUN_SCENE_KEYS),
        "pipelines": _pick(entry.get("pipelines"), RUN_PIPELINE_KEYS),
        "memory_lows": _pick(lows, ("commit_left_mb", "card_used_mb_most", "physical_free_mb")),
        "phases": _pick(phases, ("first_frame", "scene")),
    }


def runs(ctx, query: dict) -> dict:
    limit = common.arg_int(query, "limit", 50, lo=1, hi=50)
    runner = ctx.module("runner")
    if runner is None:
        return {"runs": [], "count": 0, "why": Msg('the "Play" section did not load')}
    history = _try(lambda: runner.history(ctx), []) or []
    rows = [run_row(entry) for entry in history if isinstance(entry, dict) and entry.get("kind", "play") == "play"]
    rows.reverse()
    return {"runs": rows[:limit], "count": len(rows),
            "why": None if rows else Msg('there have been no game launches from this launcher yet')}


# ---------------------------------------------------------------- what runs now

def _runner_route(ctx, runner, action: str):
    handler = _dict(runner.routes(ctx)).get(("POST", f"/api/runner/{action}"))
    if handler is None:
        raise ApiError(tr('The "Play" section cannot {0}.', (action)), status=503)
    return handler


def preparing(ctx) -> dict | None:
    """The preparation of the shaders this launcher's runner does now: {kind: "prepare" | "play", stage,
    started_at, command}; a play start counts only at its shader stages. None when there is none."""
    runner = ctx.module("runner")
    if runner is None:
        return None
    kind = _try(lambda: runner.busy_kind())
    if kind not in ("prepare", "play"):
        return None
    run = _dict(_dict(_try(lambda: runner.state(ctx), {})).get("run"))
    stage = run.get("stage")
    if kind == "play" and stage not in PREPARE_STAGES:
        return None
    command = run.get("command")
    return {"kind": kind, "stage": stage, "started_at": _num(run.get("started_at")),
            "command": list(command) if isinstance(command, list) else None}


def _refuse_busy(ctx, what: str) -> None:
    """409 while the game, a preparation, a start of the runner or another cache action works in the cache."""
    ctx.require_no_game(what)
    runner = ctx.module("runner")
    if runner is not None and _try(lambda: runner.is_running(), False):
        raise ApiError(Msg('A launch from the launcher is running: wait for it to end.'), status=409)
    for job in ctx.jobs.list():
        if job.get("state") == "running" and str(job.get("name") or "").startswith(JOB_PREFIX):
            raise ApiError(tr('Already running: {0}. Wait for it to end or cancel it.', (job.get('title') or job.get('name'))),
                           status=409, job=job.get("id"))
    maintenance = ctx.module("maintenance")
    found = _try(lambda: maintenance.preparation(ctx)) if maintenance is not None and callable(
        getattr(maintenance, "preparation", None)) else None
    if isinstance(found, dict) and found.get("why"):
        raise ApiError(str(found["why"]), status=409, source=found.get("source"))


# ---------------------------------------------------------------- cache actions (jobs)

def cache_action(ctx, action: str, body: dict) -> dict:
    """plan, check, deep-check, repair, prune: the start script with -CacheAction, as a job of the launcher."""
    if _victoria_runtime(ctx):
        raise ApiError(Msg('This cache tool belongs to the Leonida runtime. Choose Prepare shaders to warm the VictoriaEngine cache.'), status=409)
    job_name, title, what = CACHE_ACTIONS[action]
    if action in ("repair", "prune") and _dict(body).get("confirm") is not True:
        raise ApiError((Msg('Restore', 2) if action == "repair" else Msg('Freeing up space')) + Msg(' was not confirmed.'),
                       status=400)
    config = _module(ctx, "config", Msg('Graphics'))
    if not _accepts(config.play_command, "cache_action"):
        raise ApiError(CACHE_ACTION_NOT_YET, status=503)
    _refuse_busy(ctx, what)
    try:
        command = config.play_command(ctx, prepare_only=True, cache_action=action)
    except TypeError as err:
        if "cache_action" in str(err):
            raise ApiError(CACHE_ACTION_NOT_YET, status=503) from None
        raise
    if not ctx.can_run:
        answer = common.preview(command)
        answer["action"] = action
        return answer
    job_id = ctx.jobs.start(job_name, lambda progress: _run_cache_action(ctx, action, command, progress), title=title)
    return {"job": job_id, "action": action}


def _run_cache_action(ctx, action: str, command: list, progress) -> dict:
    _job_name, title, _what = CACHE_ACTIONS[action]
    started = time.time()
    progress(None, None, tr('{0}: running the script', (title)))
    if action == "plan":
        remember_command(ctx, command, started, "plan")
    seen = {"line": "", "end": None}

    def on_line(line: str) -> None:
        mark = ctx.core.parse_mark(line)
        if mark is not None:
            if mark.get("stage") == "end":
                seen["end"] = mark
            got = _try(lambda: ctx.core.progress_of(mark))
            if got:
                done, total, _left = got
                progress(done, total, None)
            return
        ctx.log(line)
        text = line.strip()
        if text:
            seen["line"] = text[:300]
        if text.startswith(("plan:", "check:", "warm state")):
            progress(None, None, text)

    code = common.run_process(ctx, command, on_line=on_line, progress=progress)
    ctx.changed("shaders")
    if code != 0:
        tail = f": {seen['line']}" if seen["line"] else ""
        raise ApiError(tr('{0} failed: the launch script exited with code {1}{2}', (title), (code), (tail)), status=500)
    result: dict = {"action": action, "code": code}
    if action == "plan":
        plan, _why = read_status(ctx, "plan")
        summary = plan_summary(plan)
        result["plan"] = summary
        if summary is None or (summary["at"] is not None and summary["at"] < started - 5):
            result["text"] = tr('{0}: the script finished, but the status\\plan.json report was not updated: no numbers.', (title))
        elif summary["needed"] is not None and summary["ready"] is not None:
            percent = summary["percent"]
            needed = summary["needed"]
            result["text"] = (tr('Ready to play {0} of {1} {2}', (number(summary['ready'])), (number(needed)), (plural(needed, *pl('pipeline|pipelines', 1))))
                              + (f" ({number(percent, 1)} %)." if percent is not None else "."))
        else:
            result["text"] = tr('{0}: done.', (title))
    else:
        check, _why = read_status(ctx, "check")
        summary = check_summary(check)
        result["check"] = summary
        if summary is None or (summary["at"] is not None and summary["at"] < started - 5):
            result["text"] = tr('{0}: the script finished, but the status\\check.json report was not updated: no numbers.', (title))
        else:
            files = summary["files"]
            counted = (f"{number(files)} {plural(files, *pl('file|files'))}" if files is not None
                       else Msg('— files'))
            damaged, outdated = summary["damaged"], summary["outdated"]
            result["text"] = (tr('Checked {0}: damaged {1}, outdated {2}.', (counted), (number(damaged) if damaged is not None else chr(0x2014)), (number(outdated) if outdated is not None else chr(0x2014))))
    return result


# ---------------------------------------------------------------- the preparation

def prepare(ctx, body: dict) -> dict:
    """A -PrepareOnly start through the runner, with the mode, processes, priority and time budget the page chose
    (those the command cannot carry go through the control file or are said in "notes")."""
    mode = common.arg_choice(body, "mode", MODES, "precompile")
    rt = common.arg_bool(body, "rt", False)
    jobs = common.arg_int(body, "jobs", None, lo=JOBS_MIN, hi=JOBS_MAX)
    priority = common.arg_choice(body, "priority", PRIORITIES, None)
    until = common.arg_int(body, "until_minutes", 0, lo=0, hi=UNTIL_MAX_MINUTES)
    if _victoria_runtime(ctx):
        runner = _module(ctx, "runner", Msg('Play'))
        _refuse_busy(ctx, Msg('start shader preparation'))
        answer = _runner_route(ctx, runner, "play")({"prepare_only": True})
        return dict(answer, mode="precompile", asked_mode=mode, rt=False, notes=[
            Msg('VictoriaEngine warms the package cache with its own settings and worker count.')])
    config = _module(ctx, "config", Msg('Graphics'))
    runner = _module(ctx, "runner", Msg('Play'))
    _refuse_busy(ctx, Msg('start shader preparation'))
    if mode == "full" and not _accepts(config.play_command, "mode"):
        raise ApiError(FULL_NOT_YET, status=503)
    notes: list[str] = []
    if rt:
        describe = _describe(ctx) or {}
        if describe.get("ray_tracing") is True:
            rt = False
            notes.append(Msg('The profile already has ray tracing: a separate pass is not needed.'))
        elif not _accepts(config.play_command, "ray_tracing"):
            raise ApiError(RT_NOT_YET, status=503)
    request = {"prepare_only": True}
    for key, value in (("mode", mode), ("jobs", jobs), ("priority", priority),
                       ("until_minutes", until or None)):
        if value is not None and _accepts(config.play_command, key):
            request[key] = value
    if priority is not None and "priority" not in request:
        notes.append(Msg('The launch command does not take a build process priority yet: it stays as the runtime sets it.'))
    until_unix = time.time() + until * 60 if until else None
    if ctx.can_run:
        # A fresh control file: nothing left of the last preparation (a pause, a cancel, a deadline) reaches this one.
        write_control(ctx, "run", jobs=jobs, keep_until=False, until_unix=until_unix)
    answer = _runner_route(ctx, runner, "play")(request)
    answer = dict(answer) if isinstance(answer, dict) else {}
    command = answer.get("would_run") or _dict(answer.get("run")).get("command") or []
    # The mode that runs is the command's (the runner may build it from the saved launch mode), not the one asked.
    running_mode = ("full" if _has_pair(command, "-Precompile", "full") else "precompile") if command else mode
    if running_mode != mode:
        notes.append(Msg('The "Play" section does not pass the chosen mode yet: running ')
                     + (Msg('shader precompilation, not full preparation.') if running_mode == "precompile"
                        else Msg('full preparation, not shader precompilation.')))
    answer.update(mode=running_mode, asked_mode=mode, rt=rt, notes=notes)
    if answer.get("preview"):
        return answer
    st = _st(ctx)
    with st.lock:
        st.user_paused, st.user_jobs, st.cancelling = False, jobs, False
    started = _num(_dict(answer.get("run")).get("started_at")) or time.time()
    session = {"mode": running_mode, "rt": rt, "rt_pass": False, "jobs": jobs, "priority": priority,
               "until_minutes": until or None, "started": started, "ended": None, "ended_how": None,
               "totals": None, "done": None, "updated": started}
    if rt:
        session["rt_queued"] = {key: request[key] for key in ("mode", "jobs", "priority", "until_minutes")
                                if key in request}
    _write_session(ctx, session)
    remember_command(ctx, command, started, "prepare")
    for note in notes:
        ctx.log(tr('Preparation: {0}', (note)))
    ctx.changed("shaders")
    return answer


def _write_session(ctx, session: dict) -> None:
    def change(data: dict) -> dict:
        commands = data.get("commands")
        out = dict(session)
        if isinstance(commands, list):
            out["commands"] = commands
        return out

    ctx.update_json(SESSION_FILE, {}, change)


def _update_session(ctx, **changes) -> dict:
    def change(data: dict) -> dict:
        data.update(changes)
        return data

    return ctx.update_json(SESSION_FILE, {}, change)


# ---------------------------------------------------------------- control

def control(ctx, request: str, jobs: int | None = None, by: str = "user") -> dict:
    """Asks the running shader preparation to pause, resume, cancel (a drain: each build process finishes its
    pipeline, writes its part and exits; a play start then goes on to the game) or to run with `jobs` processes,
    through <cache>\\status\\warm-control.json (CONTRACT.md). 400 for another request or jobs; 409 when no
    preparation runs; 503 when the runtime cannot be asked (it writes no live warm.json)."""
    request = common.arg_choice({"request": request}, "request", CONTROL_REQUESTS)
    if _victoria_runtime(ctx):
        if request == "cancel":
            return _runner_route(ctx, _module(ctx, "runner", Msg('Play')), "stop")({})
        raise ApiError(Msg('Use Stop to end VictoriaEngine’s cache preparation.'), status=409)
    if request == "jobs":
        jobs = common.arg_int({"jobs": jobs}, "jobs", lo=JOBS_MIN, hi=JOBS_MAX)
    prep = preparing(ctx)
    if prep is None:
        raise ApiError(NOT_PREPARING, status=409)
    st = _st(ctx)
    warm, _why = read_status(ctx, "warm")
    live = warm_live(warm)
    translating = prep.get("stage") != "pipelines" and not live
    # The look at the file and the write are one step under the lock, which the governor's write and the watcher's
    # reset take too: nothing lands between them, so a cancel is never written over.
    with st.lock:
        old = _dict(read_control(ctx))
        if request != "cancel" and (st.cancelling or old.get("request") == "cancel"):
            # A cancel is never undone: a "run" written over it would set the warm to work again while the drain's
            # thread still waits to stop the runner (a hard stop of a running build 200 s later).
            raise ApiError(CANCEL_PENDING, status=409)
        if request == "pause" and translating:
            raise ApiError(TRANSLATING, status=409)
        stop_only = request == "cancel" and prep["kind"] == "prepare"     # a -PrepareOnly start can always be stopped
        if not live and not translating and request != "resume" and not stop_only:
            raise ApiError(NO_CONTROL, status=503)
        current_jobs = jobs if request == "jobs" else (_num(old.get("jobs")) or st.user_jobs)
        was_cancelling = st.cancelling
        if request == "cancel":
            st.cancelling = True                # before the write: the governor never writes after it
        try:
            if request == "pause":
                written = write_control(ctx, "pause", jobs=current_jobs)
            elif request == "resume":
                written = write_control(ctx, "run", jobs=current_jobs)
            elif request == "cancel":
                written = write_control(ctx, "cancel", jobs=current_jobs)
            else:
                written = write_control(ctx, old.get("request") if old.get("request") in ("run", "pause") else "run",
                                        jobs=jobs)
        except BaseException:
            st.cancelling = was_cancelling      # nothing was asked: the governor goes on
            raise
        if by == "user":
            if request == "pause":
                st.user_paused = True
            elif request == "resume":
                st.user_paused = False
            elif request == "jobs":
                st.user_jobs = jobs
                if st.governor is not None:
                    st.governor.set_chosen(jobs)
        st.applied = (written["request"], written.get("jobs"))
    answer = {"request": request, "written": written, "drain": live, "kind": prep["kind"], "stage": prep.get("stage")}
    if request == "cancel":
        if prep["kind"] == "prepare":
            if live:
                _drain_then_stop(ctx, st)
                answer["stopping"] = "after-drain"
            else:
                _stop_runner(ctx, Msg('shader translation stopped: what was translated is saved'))
                answer["stopping"] = "now"
        else:
            answer["stopping"] = None           # a play start goes on to the game (warm exit 4)
        _set_view(ctx, "cancelling", DRAINING if live else None, written.get("jobs"))
    elif by == "user":
        words = {"pause": Msg("Preparation: paused at the user's request."),
                 "resume": Msg("Preparation: continued at the user's request."),
                 "jobs": tr('Preparation: at most {0} processes — chosen so on the "Shaders" page.', (jobs))}
        ctx.log(words[request])
        _set_view(ctx, "paused" if written["request"] == "pause" else "running", None, written.get("jobs"))
    return answer


def _stop_runner(ctx, why: str) -> None:
    runner = ctx.module("runner")
    if runner is None or _try(lambda: runner.busy_kind()) != "prepare":
        return
    try:
        _runner_route(ctx, runner, "stop")({})
        ctx.log(tr('Preparation: {0}.', (why)))
    except ApiError as err:
        ctx.log(tr('Preparation: could not stop: {0}', (err.message)))


def _drain_then_stop(ctx, st: _State) -> None:
    """Waits (on a thread of its own, up to CANCEL_WAIT_S) for warm.json to say the drain ended, then stops the
    runner's -PrepareOnly start if it still runs. A cancel asked again meanwhile waits on the same thread."""
    deadline = time.monotonic() + CANCEL_WAIT_S

    def wait() -> None:
        while not st.stopping.is_set():
            runner = ctx.module("runner")
            if runner is None or _try(lambda: runner.busy_kind()) != "prepare":
                return
            warm, _why = read_status(ctx, "warm")
            if not warm_live(warm) or time.monotonic() >= deadline:
                break
            st.stopping.wait(0.5)
        else:
            return
        _stop_runner(ctx, Msg('the build was stopped, what was built is written'))

    thread = threading.Thread(target=wait, name="victora-shaders-drain", daemon=True)
    with st.lock:
        if st.drain is not None and st.drain.is_alive():
            return
        st.drain = thread
        thread.start()


# ---------------------------------------------------------------- the governor (pure)

class Governor:
    """The launcher's resource policy for a running preparation, as decisions from samples (no I/O: step() is
    given the time and {commit_free_mb, ram_free_mb, gpu_temp_c, cache_free_mb, dxcache_free_mb}, each None when
    not measured, and answers {request: run|pause|cancel, jobs, chosen, state, why, limited_by, reasons}).

        commit free < 4 GB            jobs = clamp((free - 3 GB) / 1 GB, 1, chosen); back up by one every 10 s
                                      while 5 GB are free (a build process takes up to 0.9 GB: no flapping)
        commit free < 2 GB for 10 s   pause, resumed when above 4 GB for 10 s; < 1.2 GB: cancel
        RAM free < 1.5 GB             one job fewer every 5 s, down to 1 (one more every 5 s from 2 GB free on)
        GPU >= 87 °C                  pause until <= 80 °C (a launcher policy: the build loads the CPU)
        cache drive < 3 GB            pause (resumed when 3 GB are free for 10 s); < 1 GB: cancel
        DXCache drive < 5 GB          pause (resumed when 5 GB are free for 10 s)
    """

    COMMIT_FEWER_MB = 4096
    COMMIT_BASE_MB = 3072
    COMMIT_STEP_MB = 1024
    COMMIT_PAUSE_MB = 2048
    COMMIT_CANCEL_MB = 1.2 * 1024
    COMMIT_RESUME_MB = 4096
    COMMIT_MORE_MB = 5120
    HOLD_S = 10.0
    RAM_LOW_MB = 1536
    RAM_BACK_MB = 2048
    RAM_STEP_S = 5.0
    GPU_PAUSE_C = 87
    GPU_RESUME_C = 80
    CACHE_PAUSE_MB = 3072
    CACHE_CANCEL_MB = 1024
    DXCACHE_PAUSE_MB = 5120

    def __init__(self, chosen: int | None = None):
        self.chosen = self._clamp(chosen if chosen is not None else JOBS_MAX)
        self.commit_cap: int | None = None     # None: no limit of its own
        self.commit_moved: float | None = None
        self.ram_cap: int | None = None
        self.ram_moved: float | None = None
        self.since: dict = {}
        self.paused: dict = {}          # reason -> why
        self.cancelled: str | None = None
        self.allowed = self.chosen

    @staticmethod
    def _clamp(value: float, hi: int = JOBS_MAX) -> int:
        return int(max(JOBS_MIN, min(hi, value)))

    def set_chosen(self, chosen: int) -> None:
        """The user's own maximum (the page's slider, the session's jobs)."""
        self.chosen = self._clamp(chosen)
        self.allowed = min(self.allowed, self.chosen) if self.allowed else self.chosen

    def _held(self, key: str, condition: bool, now: float, hold: float) -> bool:
        if not condition:
            self.since.pop(key, None)
            return False
        return now - self.since.setdefault(key, now) >= hold

    def step(self, now: float, m: dict) -> dict:
        commit, ram = _num(m.get("commit_free_mb")), _num(m.get("ram_free_mb"))
        gpu, cache, dx = _num(m.get("gpu_temp_c")), _num(m.get("cache_free_mb")), _num(m.get("dxcache_free_mb"))
        if self.cancelled is None:
            if commit is not None and commit < self.COMMIT_CANCEL_MB:
                self.cancelled = (tr("Preparation stopped: {0} left to commit (the launcher's threshold is 1.2{1}GB). What was built is saved.", (gb_text(commit)), (NBSP)))
            elif cache is not None and cache < self.CACHE_CANCEL_MB:
                self.cancelled = (tr("Preparation stopped: {0} left on the cache drive (the launcher's threshold is 1{1}GB). What was built is saved.", (gb_text(cache)), (NBSP)))
        if self.cancelled is not None:
            return {"request": "cancel", "jobs": self.allowed, "chosen": self.chosen, "state": "cancelling",
                    "why": self.cancelled, "limited_by": None, "reasons": ["cancel"]}

        # The pauses: each reason is set when its condition holds and cleared by its own.
        if "commit" in self.paused:
            if self._held("commit-ok", commit is not None and commit > self.COMMIT_RESUME_MB, now, self.HOLD_S):
                del self.paused["commit"]
        elif self._held("commit-low", commit is not None and commit < self.COMMIT_PAUSE_MB, now, self.HOLD_S):
            self.paused["commit"] = (tr("Preparation paused: {0} free to commit for more than 10 s (the launcher's threshold is 2{1}GB).", (gb_text(commit)), (NBSP)))
        if "gpu" in self.paused:
            if gpu is not None and gpu <= self.GPU_RESUME_C:
                del self.paused["gpu"]
        elif gpu is not None and gpu >= self.GPU_PAUSE_C:
            self.paused["gpu"] = (tr("Preparation paused: the graphics card heated up to {0} °C (the launcher's threshold is {1} °C, it continues at {2} °C).", (number(gpu)), (self.GPU_PAUSE_C), (self.GPU_RESUME_C)))
        for key, free, floor, where in (("cache", cache, self.CACHE_PAUSE_MB, Msg('the cache drive')),
                                        ("dxcache", dx, self.DXCACHE_PAUSE_MB, Msg('the driver cache drive'))):
            if key in self.paused:
                if self._held(key + "-ok", free is not None and free >= floor, now, self.HOLD_S):
                    del self.paused[key]
            elif free is not None and free < floor:
                self.paused[key] = (tr('Preparation paused: {0} has {1} free (at least {2} is needed).', (where), (gb_text(free)), (gb_text(floor))))

        # The processes: each limit falls at once (commit) or step by step (RAM) and comes back one by one.
        if commit is not None and commit < self.COMMIT_FEWER_MB:
            formula = self._clamp((commit - self.COMMIT_BASE_MB) // self.COMMIT_STEP_MB, self.chosen)
            self.commit_cap = min(self.commit_cap or self.chosen, formula)
            self.commit_moved = now
        elif self.commit_cap is not None and commit is not None and commit >= self.COMMIT_MORE_MB:
            if self.commit_moved is None or now - self.commit_moved >= self.HOLD_S:
                self.commit_cap = None if self.commit_cap + 1 >= self.chosen else self.commit_cap + 1
                self.commit_moved = now
        if ram is not None and ram < self.RAM_LOW_MB:
            if self.ram_moved is None or now - self.ram_moved >= self.RAM_STEP_S:
                self.ram_cap = max(JOBS_MIN, min(self.ram_cap or self.chosen, self.allowed) - 1)
                self.ram_moved = now
        elif self.ram_cap is not None and ram is not None and ram >= self.RAM_BACK_MB:
            if self.ram_moved is None or now - self.ram_moved >= self.RAM_STEP_S:
                self.ram_cap = None if self.ram_cap + 1 >= self.chosen else self.ram_cap + 1
                self.ram_moved = now
        commit_cap = self.commit_cap if self.commit_cap is not None else self.chosen
        ram_cap = self.ram_cap if self.ram_cap is not None else self.chosen
        self.allowed = max(JOBS_MIN, min(self.chosen, commit_cap, ram_cap))
        limited_by = None
        if self.allowed < self.chosen:
            limited_by = "commit" if commit_cap <= ram_cap else "ram"
        if self.paused:
            reasons = sorted(self.paused)
            return {"request": "pause", "jobs": self.allowed, "chosen": self.chosen, "state": "paused",
                    "why": self.paused[reasons[0]], "limited_by": limited_by, "reasons": reasons}
        why = None
        if limited_by == "commit":
            why = (tr('Preparation: {0} processes instead of {1} — {2} free to commit.', (self.allowed), (self.chosen), (gb_text(commit))))
        elif limited_by == "ram":
            why = tr('Preparation: {0} processes instead of {1} — {2} of RAM free.', (self.allowed), (self.chosen), (gb_text(ram)))
        return {"request": "run", "jobs": self.allowed, "chosen": self.chosen,
                "state": "limited" if limited_by else "running", "why": why, "limited_by": limited_by, "reasons": []}


def measure(ctx) -> dict:
    """What the governor reads once a second: commit and RAM (GlobalMemoryStatusEx; else the hardware sample), the
    GPU's temperature (the sample: nvidia-smi), the free space of the cache's drive and the driver cache's drive."""
    out = {"commit_free_mb": None, "ram_free_mb": None, "gpu_temp_c": None, "cache_free_mb": None,
           "dxcache_free_mb": None}
    memory = common.memory_status()
    if memory:
        out["commit_free_mb"], out["ram_free_mb"] = memory.get("commit_free_mb"), memory.get("ram_free_mb")
    hardware = ctx.module("hardware")
    sample = _dict(_try(hardware.latest) if hardware is not None else None)
    if sample and _fresh(sample.get("t")):
        if out["commit_free_mb"] is None and _num(sample.get("commit_limit_mb")) is not None \
                and _num(sample.get("commit_used_mb")) is not None:
            out["commit_free_mb"] = sample["commit_limit_mb"] - sample["commit_used_mb"]
        if out["ram_free_mb"] is None and _num(sample.get("ram_total_mb")) is not None \
                and _num(sample.get("ram_used_mb")) is not None:
            out["ram_free_mb"] = sample["ram_total_mb"] - sample["ram_used_mb"]
        out["gpu_temp_c"] = _num(sample.get("gpu_temp_c"))
    cache = common.disk_usage(cache_folder(ctx))
    dx = common.disk_usage(dxcache_folder(ctx))
    out["cache_free_mb"] = cache["free_mb"] if cache else None
    out["dxcache_free_mb"] = dx["free_mb"] if dx else None
    return out


# ---------------------------------------------------------------- the watcher (start/stop)

def _set_view(ctx, state_name: str, why: str | None, jobs_allowed: object, key: tuple | None = None) -> None:
    """The governor's state as the page sees it; published on the topic "shaders" when it changes."""
    st = _st(ctx)
    view = {"state": state_name, "why": why, "jobs_allowed": jobs_allowed}
    key = key if key is not None else (state_name, why, jobs_allowed)
    with st.lock:
        if st.view_key == key:
            st.view = view
            return
        st.view, st.view_key = view, key
    try:
        ctx.bus.publish(TOPIC, view)
    except Exception:   # a launcher that is closing: nobody is left to tell
        traceback.print_exc()


def _control_plain(control: dict | None) -> bool:
    """Whether the control file asks nothing of a warm (no file, or {request: run} alone)."""
    return control is None or (control.get("request") == "run" and "jobs" not in control
                               and "until_unix" not in control)


OWN_WRITE_GRACE_S = 30.0       # a "run" this launcher wrote this recently is prepare()'s, for the start beginning


def _reset_control(ctx, now: float | None = None, since: int | None = None, force: bool = False) -> None:
    """Rewrites a control file left with a pause, a cancel, a process count or a deadline as a plain {request:
    run}: what was asked of one preparation never reaches the next. A "run" this launcher wrote in the last 30 s is
    kept unless `force` (prepare() writes it just before the runner starts); a pause or a cancel never is. With
    `since` (the count of writes when the watcher looked at the runner), a write made after that look wins: a
    preparation that began meanwhile is being asked something. A preview launcher (--no-run) writes nothing in the
    runtime's folder."""
    if not ctx.can_run:
        return
    st = _st(ctx)
    now = time.time() if now is None else now
    with st.lock:                       # (control() looks and writes under it too: nothing lands in between)
        if since is not None and st.writes != since:
            return
        control = read_control(ctx)
        if control is None or _control_plain(control):
            return
        if not force and control.get("request") == "run" and now - st.own_write < OWN_WRITE_GRACE_S:
            return
        try:
            write_control(ctx, "run", keep_until=False)
        except OSError:
            traceback.print_exc()


def _close_session(ctx, session: dict, warm: dict | None) -> dict:
    """Ends the open session: how it ended, from warm.json (when it is this session's) or the runner's verdict."""
    started = _num(session.get("started")) or 0.0
    how = None
    if isinstance(warm, dict) and (_num(warm.get("started_unix")) or 0) >= started - 5 \
            and warm.get("state") in WARM_ENDED:
        how = warm["state"]
    ended = _num(_dict(warm).get("updated_unix")) if how else None
    if how is None:
        runner = ctx.module("runner")
        run = _dict(_dict(_try(lambda: runner.state(ctx), {})).get("run")) if runner is not None else {}
        if run.get("kind") == "prepare" and (_num(run.get("started_at")) or 0) >= started - 5 and not run.get("busy"):
            how = "cancelled" if run.get("stop") else ("done" if run.get("fine") else "failed")
            ended = _num(run.get("ended_at"))
    if how is None:
        how = "interrupted"
        ended = _num(session.get("updated")) or started
    return _update_session(ctx, ended=ended or time.time(), ended_how=how)


def _start_rt_pass(ctx, queued: dict) -> None:
    """The second, ray-traced preparation queued by a prepare with rt (only where config takes ray_tracing)."""
    runner, config = ctx.module("runner"), ctx.module("config")
    if runner is None or config is None or not _accepts(config.play_command, "ray_tracing"):
        ctx.log(Msg('Preparation of the profile with ray tracing was not started: ') + RT_NOT_YET)
        return
    request = {"prepare_only": True, "ray_tracing": True, **queued}
    if ctx.can_run:
        # A fresh control file, as prepare() writes one: the first pass's pause, cancel or deadline must not end this one.
        until = _num(queued.get("until_minutes"))
        write_control(ctx, "run", jobs=queued.get("jobs"), keep_until=False,
                      until_unix=(time.time() + until * 60) if until else None)
    try:
        answer = _dict(_runner_route(ctx, runner, "play")(request))
    except ApiError as err:
        ctx.log(tr('Preparation of the profile with ray tracing was not started: {0}', (err.message)))
        return
    command = _dict(answer.get("run")).get("command") or answer.get("would_run") or []
    if not _has_pair(command, "-RayTracing"):
        ctx.log(Msg('Preparation of the profile with ray tracing: the "Play" section did not pass -RayTracing, the current profile is being prepared.'))
    started = _num(_dict(answer.get("run")).get("started_at")) or time.time()
    _write_session(ctx, {"mode": queued.get("mode", "precompile"), "rt": False, "rt_pass": True,
                         "jobs": queued.get("jobs"), "priority": queued.get("priority"),
                         "until_minutes": queued.get("until_minutes"), "started": started, "ended": None,
                         "ended_how": None, "totals": None, "done": None, "updated": started})
    remember_command(ctx, command, started, "prepare")


def tick(ctx, now: float | None = None) -> None:
    """One look of the watcher: the start and end of a preparation (the control file reset, the session opened,
    updated and closed, the commands' hashes noted), and the governor while one runs."""
    st = _st(ctx)
    now = time.time() if now is None else now
    with st.lock:
        writes = st.writes              # (before the look at the runner: see _reset_control's `since`)
    prep = preparing(ctx)
    warm, _why = read_status(ctx, "warm")
    live = warm_live(warm, now)
    with st.lock:
        before, st.prep = st.prep, prep
    if prep is not None and (before is None or before.get("started_at") != prep.get("started_at")):
        _entered(ctx, st, prep)
    if prep is None and before is not None:
        with st.lock:
            st.governor, st.applied, st.cancelling = None, None, False
            st.user_paused, st.no_control_said = False, False
    session = _session(ctx)
    if session.get("started") and session.get("ended") is None:
        if prep is None and not live:
            closed = _close_session(ctx, session, warm)
            queued = closed.get("rt_queued")
            if isinstance(queued, dict) and not closed.get("rt_pass"):
                _update_session(ctx, rt_queued=None)
                if closed.get("ended_how") in ("done", "done-budget"):
                    _start_rt_pass(ctx, queued)
                else:
                    ctx.log(Msg('Preparation of the profile with ray tracing was not started: the first preparation did not finish.'))
        elif isinstance(warm, dict) and (_num(warm.get("started_unix")) or 0) >= session["started"] - 5:
            done = _dict(warm.get("done"))
            shaders, _w = read_status(ctx, "shaders")
            totals = {"pipelines": warm_summary(warm, now)["todo"], "shaders": _num(_dict(shaders).get("total"))}
            counts = {"pipelines": _sum(done.get("made"), done.get("refused"), done.get("crashed"), done.get("hung")),
                      **{key: _num(done.get(key)) for key in ("made", "refused", "crashed", "hung")}}
            if session.get("totals") != totals or session.get("done") != counts:      # (written when it moved)
                _update_session(ctx, updated=now, totals=totals, done=counts)
    if prep is None:
        if not live:        # nothing of this launcher prepares and no warm runs: what the file asks is a leftover
            _reset_control(ctx, now, since=writes)
        _set_view(ctx, "idle", None, None)
        return
    _govern(ctx, st, prep, warm, live, now)


def _entered(ctx, st: _State, prep: dict) -> None:
    """A preparation began: its command's hash is noted, a control file older than it is reset, the governor made.

    Older than the start is a leftover for a play start, which writes no control file before it begins, and for a
    pause or a cancel (prepare() writes "run"); prepare()'s own "run", written just before the runner starts, is
    reset only when it is more than 30 s older than the start."""
    known = _num(prep.get("started_at"))
    started = known or time.time()
    remember_command(ctx, prep.get("command"), started, prep["kind"])
    with st.lock:
        writes = st.writes              # (a request of the page that lands after this look is never reset)
    try:
        mtime = os.path.getmtime(control_path(ctx))
    except OSError:
        mtime = None
    if mtime is not None:
        older = known is not None and mtime < known
        asked = _dict(read_control(ctx)).get("request")
        leftover = older and (prep["kind"] == "play" or asked in ("pause", "cancel"))
        if leftover or mtime < started - OWN_WRITE_GRACE_S:
            _reset_control(ctx, since=writes, force=True)
    session = _session(ctx)
    if prep["kind"] == "prepare" and not (session.get("started") and session.get("ended") is None):
        command = prep.get("command") or []
        _write_session(ctx, {"mode": "full" if _has_pair(command, "-Precompile", "full") else "precompile",
                             "rt": False, "rt_pass": False, "jobs": None, "priority": None, "until_minutes": None,
                             "started": started, "ended": None, "ended_how": None, "totals": None, "done": None,
                             "updated": started, "from": "runner"})
        session = _session(ctx)
    chosen = _num(_dict(read_control(ctx)).get("jobs")) or (_num(session.get("jobs")) if prep["kind"] == "prepare"
                                                            else None)
    with st.lock:
        st.governor = Governor(int(chosen) if chosen else None)
        st.applied = None
        st.cancelling = False
        st.no_control_said = False
        st.user_jobs = int(chosen) if chosen else None    # (the count of a past start is never this one's)


def _govern(ctx, st: _State, prep: dict, warm: dict | None, live: bool, now: float) -> None:
    if not ctx.can_run:
        return                  # a preview launcher has no preparation of its own to govern: it writes nothing
    with st.lock:
        governor = st.governor
        if governor is None:
            governor = st.governor = Governor(st.user_jobs)
        cancelling = st.cancelling
    if cancelling:
        return
    if _dict(read_control(ctx)).get("request") == "cancel":
        # A cancel this launcher did not see asked (another launcher, or this one before a restart): it is never
        # written over; the next seconds only watch the drain.
        with st.lock:
            st.cancelling = True
        _set_view(ctx, "cancelling", DRAINING if live else None, _num(_dict(read_control(ctx)).get("jobs")))
        return
    asked = _num(_dict(_dict(warm).get("processes")).get("asked")) if live else None
    if asked and st.user_jobs is None and governor.chosen == JOBS_MAX and asked < JOBS_MAX:
        governor.set_chosen(int(asked))
    measure_fn = st.measure or measure
    decision = governor.step(now, measure_fn(ctx))
    can_ask = live or prep.get("stage") != "pipelines"
    if decision["request"] == "cancel":
        with st.lock:
            st.cancelling = True            # acted on once: the next seconds only watch the drain
        ctx.log(decision["why"])
        if can_ask:
            try:
                control(ctx, "cancel", by="governor")
            except ApiError as err:
                ctx.log(tr('Preparation: {0}', (err.message)))
            except OSError as err:
                # The control file is held open by another program: nothing was asked, so the next look tries again.
                ctx.log(tr('Preparation: the control file was not written: {0}', (err)))
                with st.lock:
                    st.cancelling = False
        elif prep["kind"] == "prepare":
            _stop_runner(ctx, Msg('stopped by the launcher'))
        else:
            ctx.log(tr('Preparation: its rest cannot be skipped — {0}{1}', (NO_CONTROL[0].lower()), (NO_CONTROL[1:])))
        _set_view(ctx, "cancelling", decision["why"], decision["jobs"])
        return
    request = decision["request"]
    with st.lock:
        if st.user_paused and request == "run":
            request = "pause"
        user_jobs = st.user_jobs
        applied = st.applied
    jobs = decision["jobs"] if decision["jobs"] < decision["chosen"] else user_jobs
    key = (request, jobs)
    view_key = (decision["state"], tuple(decision["reasons"]), decision["jobs"])
    if applied is None and request == "run" and jobs == user_jobs:
        with st.lock:
            st.applied = key              # nothing asked yet: the start's own file already says this
        applied = key
    if key != applied:
        if not can_ask:
            if not st.no_control_said and decision["why"]:
                ctx.log(tr('{0} But {1}{2}', (decision['why']), (NO_CONTROL[0].lower()), (NO_CONTROL[1:])))
                st.no_control_said = True
            _set_view(ctx, decision["state"], decision["why"], decision["jobs"], view_key)
            return
        was_paused = applied is not None and applied[0] == "pause"
        error = None
        with st.lock:
            # Looked at again with the write, as one step: a cancel the page asked while the governor measured is
            # never written over, and a pause it asked meanwhile is kept.
            if st.cancelling or _dict(read_control(ctx)).get("request") == "cancel":
                return
            if st.user_paused and request == "run":
                request, key = "pause", ("pause", jobs)
            try:
                write_control(ctx, request, jobs=jobs)
            except OSError as err:
                error = err
            else:
                st.applied = key
        if error is not None:
            ctx.log(tr('Preparation: the control file was not written: {0}', (error)))
            return
        if decision["why"]:
            ctx.log(decision["why"])
        elif was_paused and request == "run":
            ctx.log(RESUMED)
        elif jobs is None or jobs == user_jobs:
            ctx.log(tr('Preparation: {0} processes again.', (decision['jobs'])))
    _set_view(ctx, "paused" if request == "pause" else decision["state"], decision["why"] or (
        Msg("Paused at the user's request.") if request == "pause" and st.user_paused else None), decision["jobs"],
        view_key + (request,))


def _watch(ctx, st: _State) -> None:
    while not st.stopping.wait(TICK_S):
        try:
            tick(ctx)
        except Exception:   # the watcher never dies: the next second tries again
            traceback.print_exc()


def start(ctx) -> None:
    """The watcher and governor: once a second, acting only while a preparation runs."""
    st = _st(ctx)
    stop(ctx)
    st.stopping = threading.Event()
    try:
        tick(ctx)
    except Exception:
        traceback.print_exc()
    st.thread = threading.Thread(target=_watch, args=(ctx, st), name="victora-shaders-governor", daemon=True)
    st.thread.start()


def stop(ctx) -> None:
    st = _st(ctx)
    st.stopping.set()
    thread, st.thread = st.thread, None
    if thread is not None and thread is not threading.current_thread():
        thread.join(timeout=2)


# ---------------------------------------------------------------- routes

def routes(ctx) -> dict:
    _st(ctx)

    def check(body: dict) -> dict:
        deep = common.arg_bool(body, "deep", False)
        return cache_action(ctx, "deep-check" if deep else "check", body)

    return {
        ("GET", "/api/shaders/overview"): lambda _query: overview(ctx),
        ("GET", "/api/shaders/gate"): lambda _query: gate(ctx),
        ("GET", "/api/shaders/runs"): lambda query: runs(ctx, query),
        ("POST", "/api/shaders/plan"): lambda body: cache_action(ctx, "plan", body),
        ("POST", "/api/shaders/check"): check,
        ("POST", "/api/shaders/repair"): lambda body: cache_action(ctx, "repair", body),
        ("POST", "/api/shaders/prune"): lambda body: cache_action(ctx, "prune", body),
        ("POST", "/api/shaders/prepare"): lambda body: prepare(ctx, body),
        ("POST", "/api/shaders/pause"): lambda _body: control(ctx, "pause"),
        ("POST", "/api/shaders/resume"): lambda _body: control(ctx, "resume"),
        ("POST", "/api/shaders/cancel"): lambda _body: control(ctx, "cancel"),
        ("POST", "/api/shaders/jobs"): lambda body: control(ctx, "jobs", common.arg_int(body, "n", lo=JOBS_MIN,
                                                                                         hi=JOBS_MAX)),
    }
