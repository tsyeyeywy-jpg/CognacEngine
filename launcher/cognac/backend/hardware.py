"""Cognac Launcher backend: this PC's facts and the once-a-second sampler (owner: MONITOR).

Where every number comes from (nothing here is estimated, and nothing on the PC is changed: no program is closed,
the page file is never touched):

    facts       the registry (processor name, display adapters with their memory and driver, page file settings),
                GetLogicalProcessorInformation (cores), GlobalMemoryStatusEx (RAM, commit), shutil.disk_usage (drives),
                os.path.getsize of the page files, EnumDisplayDevicesW (which adapters are present) and, where it
                exists, one `nvidia-smi --query-gpu=index,name,driver_version,memory.total`. Read on a background
                thread at the start and every ten minutes; core.read_facts() (one PowerShell call, seconds) only when
                that fast path fails, and never on a request's thread.
    samples     once a second: NtQuerySystemInformation(SystemProcessorPerformanceInformation) for the load of each
                logical processor, GlobalMemoryStatusEx, the last line of ONE long-lived
                `nvidia-smi --query-gpu=... -l 1` child (restarted when it dies) and, while a run is live, the game's
                own run-status.json. 900 samples are kept (15 minutes) and each is published as the event "sample".
    processes   NtQuerySystemInformation(SystemProcessInformation): private bytes (what counts against commit) and
                working set of every process, by program name (one `tasklist /FO CSV` when that call fails).

    pc          backend/machine.py: this PC as ONE account for every page (each adapter with its own and its shared
                memory apart, keyed by vendor:device:subsystem; the adapter Cognac.exe really used, from its log; the
                processor, RAM, the selected monitor, the game's and the cache's drives; GPU, Direct3D 12, DLSS, FSR,
                XeSS, Reflex and frame generation in the active runtime; the one recommendation). pc(ctx) gathers it.

Routes: GET /api/hardware/facts[?refresh=1], /history?seconds=N, /processes?limit=N&all=0|1, /warnings?console=..,
/latest, /capabilities, /pc[?refresh=1&target=1440p]; POST /api/hardware/capabilities/refresh (a job: gpu_probe.py
again), /optimize {apply}, /pc/select {adapter, display}.
Cross-module: facts(ctx), warnings(ctx, console), latest(), recommend(ctx), capabilities(ctx), explain_for(...),
pc(ctx, refresh=False, target=None).
"""
from __future__ import annotations

import collections
import csv
import ctypes
import importlib.util
import io
import math
import os
import re
import shutil
import subprocess
import sys
import threading
import time
import traceback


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
Msg, tr, pl = common.Msg, common.tr, common.pl
# This PC as one account (adapters by id, the adapter used, the checks, the one recommendation): backend/machine.py.
machine = common.load_by_path("cognac_machine", os.path.join(os.path.dirname(os.path.abspath(__file__)), "machine.py"))
PC_FILE = "tuning"          # <settings folder>\tuning.json: the adapter and the monitor the player chose

HISTORY = 900               # samples kept: one a second, fifteen minutes
INTERVAL = 1.0              # seconds between two samples
FACTS_EVERY = 600.0         # seconds between two readings of the facts
GPU_STALE = 3.5             # seconds after which an nvidia-smi reading is no longer shown
STATUS_STALE_MS = 5000      # a run-status.json not rewritten for this long belongs to a run that is over
PROCESSES_REUSE = 2.0       # seconds a process list is reused by the next request
CONSOLES = ("series-s", "series-x")
CONSOLE_NAMES = {"series-s": "Series S", "series-x": "Series X"}
# Measured needs of a run (d3d12/scripts/start-checks.ps1, 2026-12-01), as the core has them; the fallback is the same.
NEED_COMMIT_GB = {"series-s": 27.0, "series-x": 34.0}
NEED_RAM_GB = {"series-s": 17.0, "series-x": 22.0}

GPU_CLASS = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"
CPU_KEY = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"
MEMORY_KEY = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management"
OS_KEY = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"

# nvidia-smi: the fields of the running child, and the keys they become in a sample. "index" first, so that a PC with
# two NVIDIA cards has each line put to its card.
SMI_FIELDS = ("index", "utilization.gpu", "memory.used", "memory.total", "temperature.gpu", "power.draw", "fan.speed",
              "clocks.current.graphics")
SMI_KEYS = ("index", "gpu_percent", "vram_used_mb", "vram_total_mb", "gpu_temp_c", "gpu_power_w", "gpu_fan_percent",
            "gpu_clock_mhz")
GPU_KEYS = SMI_KEYS[1:]
SMI_FACT_FIELDS = ("index", "name", "driver_version", "memory.total")
SMI_RESTART = (2.0, 5.0, 15.0, 30.0, 60.0)      # seconds before the n-th restart of a child that died

# Windows' own processes: not the reader's to close (the list of start-checks.ps1, and the few it cannot see).
SYSTEM_PROGRAMS = frozenset(name.casefold() for name in (
    "Idle", "System", "Secure System", "Registry", "Memory Compression", "MemCompression", "smss.exe", "csrss.exe",
    "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "LsaIso.exe", "svchost.exe", "fontdrvhost.exe",
    "dwm.exe", "audiodg.exe", "MsMpEng.exe"))
GAME_PROGRAMS = frozenset(("leonida.exe", "leonida_sm.exe"))

PROFILE_NAMES = {"performance": Msg('Performance'), "lite": Msg('Light graphics'), "balanced": Msg('Balanced'),
                 "quality": Msg('Quality'), "ultra": Msg('Ultra'), "rtx3060": "RTX 3060 12 GB",
                 "rtx3060-next": Msg('RTX-optimized (rtx3060-next)'), "custom": Msg('Custom settings')}
# The tier each profile stands for on the Hardware page (Очень низкое .. Ультра, RTX-оптимизированный).
PROFILE_TIERS = {"performance": Msg('Very low'), "lite": Msg('Low'), "balanced": Msg('Average'), "quality": Msg('High'),
                 "ultra": Msg('Ultra'), "rtx3060": "RTX 3060 12 GB", "rtx3060-next": Msg('RTX-optimized'),
                 "custom": Msg('Custom settings')}

REFERENCE_PROFILES = ("rtx3060", "rtx3060-next")     # measured on, and recommended to, the RTX 3060 12 GB only

# What the runtime needs (READ IN CODE: d3d12/README.md "How to run it": Windows 10/11 x64, a CPU with AVX2, a
# Direct3D 12 card with shader model 6.6 and mesh shaders; d3d12/scripts/play-nvidia.ps1: Windows 10's own Direct3D 12
# stops at 6.5 and needs Microsoft's newer runtime, D3D12\D3D12Core.dll beside leonida.exe).
NEED_SHADER_MODEL = (6, 6)
# Video memory (READ IN CODE): under 6 GB the runtime takes its small-card path (play-nvidia.ps1 $smallCard), and
# the play set puts up to 4.5 GB on a card before any texture (start-checks.ps1 $LeonidaVramFloorGB).
SMALL_CARD_GB = 6.0
VRAM_PLAY_SET_GB = 4.5
# The drive of the caches (READ IN CODE, start-checks.ps1 Test-LeonidaDisk): under 1 GB a start stops, under 6 GB it
# is low ("a first start writes 1.5 GB of them, more with every place seen"); NVIDIA's own cache takes 3 to 4 GB.
CACHE_DISK_STOP_GB = 1.0
CACHE_DISK_LOW_GB = 6.0
DRIVER_CACHE_GB = 4.0
PROBE_TIMEOUT_S = 25.0
# NVML's architecture -> the GeForce RTX generation it is (only cards with tensor cores, the RTX ones, run DLSS).
ARCH_GENERATION = {"turing": "RTX 20", "ampere": "RTX 30", "ada": "RTX 40", "blackwell": "RTX 50"}
CC_ARCH = {"7.5": "turing", "8.6": "ampere", "8.7": "ampere", "8.9": "ada", "10.0": "blackwell",
           "12.0": "blackwell"}

# Why a sensor has no number (shown under its em dash).
WHY_CPU_TEMP = Msg('Windows has no standard CPU temperature sensor')
WHY_NO_SMI = (Msg("nvidia-smi not found: without it Windows does not report the graphics card's load, temperature and power (the card is not NVIDIA or the driver lacks this utility)"))
WHY_NA = Msg('the graphics card does not report this value (nvidia-smi: [N/A])')
WHY_SMI_WAIT = Msg('nvidia-smi has not sent data yet')
WHY_SMI_STALE = Msg('nvidia-smi has sent no data for more than 3 seconds')
WHY_TEST = Msg("nvidia-smi is not run in the launcher's test mode")
WHY_NO_GAME = Msg('Game not running')
WHY_NOT_WINDOWS = Msg('available only on Windows')


# ---------------------------------------------------------------- small pure helpers (tested)

def _number(value: object) -> float | None:
    """A finite number, or None (bool, text, NaN and infinities are not numbers here)."""
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    return float(value) if math.isfinite(value) else None


def _positive(value: object) -> float | None:
    number = _number(value)
    return number if number is not None and number > 0 else None


def _not_negative(value: object) -> float | None:
    number = _number(value)
    return number if number is not None and number >= 0 else None


def _round(value: float | None, digits: int = 1) -> float | None:
    return None if value is None else round(value, digits)


def gb_text(value: float, digits: int = 1) -> str:
    """A number of gigabytes as the interface writes it: 20.25 -> "20.3" ("20,3" in Russian)."""
    text = f"{value:.{digits}f}"
    return text.replace(".", ",") if common.language() == "ru" else text


def russian_decimals(text: str) -> str:
    """The core's lines write "20.2 GB"; the launcher's Russian pages write the decimal comma."""
    return re.sub(r"(?<=\d)\.(?=\d)", ",", text) if common.language() == "ru" else text


# The core's (tools/leonida_launcher.py, not edited here) words for commit, as this launcher says them.
_CORE_WORDS = ((Msg('Little free commit (RAM + page file)'), Msg('Little free committable memory (RAM + page file)')),)


def launcher_words(text: str) -> str:
    """A line of the core's in this launcher's words: the decimal comma in Russian, and "committable memory" for
    commit."""
    text = russian_decimals(text)
    for core_words, ours in _CORE_WORDS:
        text = text.replace(tr(core_words), tr(ours))
    return text


def plural_ru(count, one: str, few: str, many: str) -> str:
    """The form of a word that goes with `count` in the current language: plural_ru(5, *pl("file|files"))."""
    return common.plural(count, one, few, many)


def cpu_percent(previous: list | None, current: list | None) -> tuple[float | None, list]:
    """The load of the processor between two readings of NtQuerySystemInformation: (total %, [% of each logical
    processor]). A reading is a list of (idle, kernel, user) tick counters, kernel time including idle time. A
    processor whose counters did not move (or went back) is None; the total is None when none moved."""
    if not previous or not current or len(previous) != len(current):
        return None, []
    cores: list = []
    busy_sum = all_sum = 0
    for before, after in zip(previous, current):
        idle = after[0] - before[0]
        spent = (after[1] - before[1]) + (after[2] - before[2])
        if spent <= 0 or idle < 0:
            cores.append(None)
            continue
        busy = min(max(spent - idle, 0), spent)
        cores.append(round(100.0 * busy / spent, 1))
        busy_sum += busy
        all_sum += spent
    total = round(100.0 * busy_sum / all_sum, 1) if all_sum > 0 else None
    return total, cores


def _smi_value(word: str) -> tuple[bool, float | None]:
    """(is it a value, the number): "[N/A]" and its kin are values the card does not give (None)."""
    text = word.strip()
    if not text or (text.startswith("[") and text.endswith("]")) or text.casefold() in ("n/a", "not supported"):
        return True, None
    try:
        number = float(text)
    except ValueError:
        return False, None
    return (True, number) if math.isfinite(number) else (False, None)


def parse_smi_line(line: str, keys: tuple = SMI_KEYS) -> dict | None:
    """One line of `nvidia-smi --query-gpu=<SMI_FIELDS> --format=csv,noheader,nounits` as {key: number or None}: a
    value the card does not give ("[N/A]", "[Not Supported]") is None. None when the line is not such a line (a
    warning, a header, garbage, a field missing)."""
    if not isinstance(line, str):
        return None
    parts = line.strip().split(",")
    if len(parts) != len(keys):
        return None
    reading: dict = {}
    for key, part in zip(keys, parts):
        ok, value = _smi_value(part)
        if not ok:
            return None
        reading[key] = value
    index = reading.get("index")
    if "index" in reading:
        if index is None or index < 0 or index != int(index):
            return None
        reading["index"] = int(index)
    return reading


def parse_smi_facts(text: str) -> list[dict]:
    """`nvidia-smi --query-gpu=index,name,driver_version,memory.total --format=csv,noheader,nounits` as
    [{index, name, driver, memory_mb}]; lines that are not that are left out."""
    cards = []
    for row in csv.reader(io.StringIO(text or ""), skipinitialspace=True):
        if len(row) != 4:
            continue
        index, name, driver, memory = (part.strip() for part in row)
        if not index.isdigit() or not name or name.startswith("["):
            continue
        ok, memory_mb = _smi_value(memory)
        cards.append({"index": int(index), "name": name, "driver": driver if re.fullmatch(r"[\d.]+", driver) else "",
                      "memory_mb": int(memory_mb) if ok and memory_mb is not None else None})
    return cards


def parse_paging_files(entries: object) -> tuple[str, list[dict]]:
    """The registry's PagingFiles (REG_MULTI_SZ) as (mode, [{drive, path, min_mb, max_mb, grows}]).

    mode: "auto" ("?:\\pagefile.sys": Windows manages the page files of every drive), "system" (a file whose size
    Windows picks: "C:\\pagefile.sys 0 0" or no sizes), "custom" (a range: it grows up to its maximum), "fixed" (the
    same initial and maximum size: it never grows), "none" (no page file). A file grows (start-checks.ps1's rule) when
    Windows manages it, when its sizes are 0 and 0 or not given, or when its maximum is over its initial size."""
    if isinstance(entries, str):
        entries = [entries]
    if not isinstance(entries, (list, tuple)):
        entries = []
    files: list[dict] = []
    auto = False
    for entry in entries:
        if not isinstance(entry, str) or not entry.strip():
            continue
        match = re.fullmatch(r"\s*(.+?\.sys)(?:\s+(\d+)\s+(\d+))?\s*", entry, re.IGNORECASE)
        if not match:
            continue
        path = match.group(1)
        if path.startswith("?:"):
            auto = True
            continue
        low = int(match.group(2)) if match.group(2) else 0
        high = int(match.group(3)) if match.group(3) else 0
        system = low == 0 and high == 0
        files.append({"drive": path[:2].upper() if path[1:2] == ":" else "", "path": path,
                      "min_mb": None if system else low, "max_mb": None if system else high,
                      "grows": system or high > low, "kind": "system" if system else ("fixed" if high == low else "custom")})
    if auto:
        return "auto", files
    if not files:
        return "none", []
    kinds = {f["kind"] for f in files}
    mode = "system" if "system" in kinds else ("custom" if "custom" in kinds else "fixed")
    return mode, files


def parse_tasklist_csv(text: str) -> list[dict]:
    """`tasklist /FO CSV /NH` as [{name, pid, private_mb (None: tasklist does not say), ws_mb}]. The memory column is
    written the way the Windows language writes it ("123,456 K", "123 456 КБ"): its digits are kilobytes."""
    rows = []
    for row in csv.reader(io.StringIO(text or "")):
        if len(row) < 5 or not row[1].strip().isdigit():
            continue
        digits = re.sub(r"\D", "", row[4])
        rows.append({"name": row[0].strip(), "pid": int(row[1].strip()), "private_mb": None,
                     "ws_mb": round(int(digits) / 1024, 1) if digits else None})
    return rows


def group_programs(rows: list[dict], skip_pid: int | None = None) -> list[dict]:
    """Processes by program name (case aside), summed: [{name, count, private_mb, ws_mb, kind}], the most private
    memory first (then working set). kind: "system" (Windows' own: not closed by anyone), "game" or "program"."""
    groups: dict = {}
    for row in rows:
        name = str(row.get("name") or "").strip()
        if not name or row.get("pid") == skip_pid:
            continue
        key = name.casefold()
        group = groups.get(key)
        if group is None:
            kind = "system" if key in SYSTEM_PROGRAMS else ("game" if key in GAME_PROGRAMS else "program")
            group = groups[key] = {"name": name, "count": 0, "private_mb": None, "ws_mb": None, "kind": kind}
        group["count"] += 1
        for field in ("private_mb", "ws_mb"):
            value = _number(row.get(field))
            if value is not None:
                group[field] = round((group[field] or 0) + value, 1)
    return sorted(groups.values(), key=lambda g: (-(g["private_mb"] or -1), -(g["ws_mb"] or -1), g["name"].casefold()))


def game_numbers(status: object, now_ms: float) -> dict | None:
    """What the game says of itself (run-status.json) as a sample's "game" part; None when the file is not of a live
    run (missing, not rewritten for STATUS_STALE_MS, or the run ended). Frame numbers are the scene's only: logos,
    films and menus give "menu_fps" (not the game's frame rate). A frame that has not come for a second or more is a
    real 0 frames a second, and its age is the frame's length so far."""
    if not isinstance(status, dict) or not isinstance(status.get("phases"), dict):
        return None
    updated = _number(status.get("updated_unix_ms"))
    if updated is None or now_ms - updated > STATUS_STALE_MS or now_ms - updated < -STATUS_STALE_MS:
        return None
    if status.get("ended") or status.get("exit_code") is not None:
        return None
    now = status.get("now") if isinstance(status.get("now"), dict) else {}
    memory = status.get("memory") if isinstance(status.get("memory"), dict) else {}
    pipelines = status.get("pipelines") if isinstance(status.get("pipelines"), dict) else {}
    process = status.get("process") if isinstance(status.get("process"), dict) else {}
    first = "first_frame" in status["phases"]
    scene = first and bool(now.get("scene"))
    age = _number(status.get("last_frame_age_ms"))
    stalled = first and age is not None and age >= 1000
    fps = 0.0 if stalled else _positive(now.get("fps"))
    frame_ms = age if stalled else _positive(now.get("frame_ms"))
    busy = _not_negative(now.get("card_busy_percent"))
    game = {
        "pid": int(status["pid"]) if isinstance(status.get("pid"), int) else None,
        "phase": str(status.get("phase") or ""),
        "uptime_ms": _not_negative(status.get("uptime_ms")),
        "first_frame": first,
        "scene": scene,
        "stalled_ms": age if stalled else None,
        "fps": _round(fps) if scene else None,
        "frame_ms": _round(frame_ms) if scene else None,
        "menu_fps": _round(fps) if first and not scene else None,
        "thread_ms": _round(_not_negative(now.get("submitting_thread_ms"))) if scene else None,
        "card_wait_ms": _round(_not_negative(now.get("card_wait_ms"))) if scene else None,
        "card_busy_percent": _round(busy) if scene else None,
        "draws": int(now["draws"]) if scene and _positive(now.get("draws")) is not None else None,
        "queued": int(pipelines["queued"]) if _not_negative(pipelines.get("queued")) is not None else None,
        "card_used_mb": _positive(memory.get("card_used_mb")),
        "card_budget_mb": _positive(memory.get("card_budget_mb")),
        "commit_left_mb": _not_negative(memory.get("commit_left_mb")),
        "cores_busy": _round(_not_negative(process.get("cores_busy"))),
    }
    times = status.get("scene") if isinstance(status.get("scene"), dict) else {}
    if (_number(times.get("frames")) or 0) > 0:
        game["run"] = {key: _round(_number(times.get(key)), 2) for key in (
            "frames", "seconds", "fps_average", "fps_median", "fps_1_percent_low", "fps_01_percent_low", "fps_least",
            "frame_ms_median", "frame_ms_99th", "frame_ms_longest", "frames_of_250_ms_or_more", "frames_over_1_s")}
    else:
        game["run"] = None
    long_frames = status.get("long_frames") if isinstance(status.get("long_frames"), dict) else {}
    causes = long_frames.get("by_cause") if isinstance(long_frames.get("by_cause"), dict) else {}
    game["long_by_cause"] = {str(k): int(v) for k, v in causes.items() if _not_negative(v) is not None}
    return game


def window(samples, seconds: float, now: float) -> list:
    """The samples of the last `seconds` before `now` (oldest first)."""
    since = now - seconds
    return [sample for sample in samples if sample.get("t", 0) > since]


def normal_console(value: object) -> str:
    """"series-s" or "series-x" from what config.describe or a query says; Series S when it says neither."""
    text = str(value or "").casefold().replace(" ", "-").replace("_", "-")
    return "series-x" if text in ("series-x", "seriesx", "x") else "series-s"


def recommend_for(facts: dict | None, caps: dict | None = None, play_build: bool | None = None) -> tuple[str, str]:
    """(profile id, why) for this PC: the launcher's one recommendation (CONTRACT.md). With the capabilities the
    probe read (`caps`, summarize_capabilities' shape) it is explain_for's choice; without them the card's name and
    memory from the facts decide, by the same rule. Only the RTX 3060 12 GB has measurements of its own (2026-12-01,
    2026-12-06): its reference is the "rtx3060-next" profile (what the owner's Play-VIctory.cmd starts) when the play
    build is there, else "rtx3060"; every card without measurements starts from a profile by its video memory."""
    if isinstance(caps, dict) and isinstance(caps.get("gpu"), dict) and caps["gpu"].get("name"):
        found = explain_for(facts, caps, play_build=play_build)
        return found["profile"], found["reason"]
    # The card by backend/machine.py's rule (a discrete card before an integrated one, an RTX card first), and the
    # RTX 3060 profiles for a desktop RTX 3060 only: a 3060 Ti, a laptop card or any other model never gets them.
    card = machine.default_adapter(machine.adapters_of(None, facts)) or {}
    name = str(card.get("name") or "")
    memory = _number(card.get("vram_gb")) or (_number((facts or {}).get("vram_gb")) if card.get("kind") != "integrated" else None)
    if re.search(r"\bRTX\s*3060\b(?!\s*Ti)", name, re.I) and not card.get("laptop"):
        if memory is not None and memory < 11:
            return "performance", (tr('{0} with {1} GB: the "RTX 3060 12 GB" profile is designed for 12 GB of video memory, so start with the "Performance" profile (the shortest draw distances and the least grass).', (name), (gb_text(memory, 0))))
        if play_build:
            return "rtx3060-next", (tr('The reference profile of this card ({0}): the same as what Play-VIctory.cmd launches (-Preset rtx3060-next, play build).', (name)))
        return "rtx3060", tr('The profile is made for this card ({0}).', (name))
    if not name:
        return "performance", (Msg('The graphics card is not detected: start with the "Performance" profile (the shortest draw distances and the least grass).'))
    return "performance", (tr('There are no measurements for {0}: start with the "Performance" profile (the shortest draw distances and the least grass) and watch the scene FPS on the "Monitoring" page.', (name)))


# ---------------------------------------------------------------- capabilities (the probe's account) and the choice

def _version_tuple(text: object) -> tuple[int, int] | None:
    match = re.fullmatch(r"(\d+)\.(\d+)", str(text or "").strip())
    return (int(match.group(1)), int(match.group(2))) if match else None


def _vendor_of(vendor_id: object, name: str) -> str:
    return {0x10DE: "nvidia", 0x1002: "amd", 0x1022: "amd", 0x8086: "intel"}.get(vendor_id, _vendor(name or ""))


def _nvml_match(adapter: dict, devices: list[dict]) -> dict | None:
    want = ((adapter.get("device_id") or 0) << 16) | (adapter.get("vendor_id") or 0)
    for device in devices:
        if isinstance(device, dict) and device.get("pci_device_id") == want:
            return device
    name = str(adapter.get("name") or "").casefold()
    return next((d for d in devices if isinstance(d, dict) and str(d.get("name") or "").casefold() == name), None)


def _reference_card(gpu: dict | None) -> bool:
    """Whether `gpu` (an entry of summarize_capabilities) is the measured card: a desktop RTX 3060 with its 12 GB."""
    gpu = gpu or {}
    return machine.is_reference({"class": machine.gpu_class(gpu.get("vendor") or "", str(gpu.get("name") or ""),
                                                            gpu.get("kind") or "discrete",
                                                            gpu.get("architecture"))[0],
                                 "name": gpu.get("name"), "vram_gb": gpu.get("vram_gb"), "laptop": gpu.get("laptop")})


def summarize_capabilities(raw: dict | None, facts: dict | None = None, selected: str | None = None) -> dict | None:
    """The probe's JSON (gpu_probe.py) as the pages show it: {gpu, gpus, cpu, ram, drives, displays, power,
    requirements, errors, read_at}. None when there is no probe answer at all. Each card carries the id, the kind
    and the own/shared memory backend/machine.py gives it; `gpu` is the adapter of that id when `selected` names
    one (the player's choice on "Подбор настроек"), else the card a start most likely uses."""
    if not isinstance(raw, dict):
        return None
    facts = facts if isinstance(facts, dict) else {}
    dxgi = raw.get("dxgi") if isinstance(raw.get("dxgi"), dict) else {}
    nvml = raw.get("nvml") if isinstance(raw.get("nvml"), dict) else {}
    adapters = [a for a in dxgi.get("adapters") or [] if isinstance(a, dict)]
    devices = [d for d in nvml.get("devices") or [] if isinstance(d, dict)]
    power = raw.get("power") if isinstance(raw.get("power"), dict) else {}
    gpus = []
    # The same adapters as backend/machine.py lists them (same order): its id, kind and own/shared memory.
    known = machine.adapters_of(raw, facts)
    for place, adapter in enumerate(adapters):
        if adapter.get("software"):
            continue
        ident = known[place] if place < len(known) and known[place]["source"] == "dxgi" else {}
        d3d = adapter.get("d3d12") if isinstance(adapter.get("d3d12"), dict) else {}
        device = _nvml_match(adapter, devices) or {}
        name = str(adapter.get("name") or device.get("name") or "")
        vendor = _vendor_of(adapter.get("vendor_id"), name)
        arch = device.get("architecture") or CC_ARCH.get(str(device.get("compute_capability") or ""))
        rtx = vendor == "nvidia" and re.search(r"\bRTX\b", name, re.I) is not None
        generation = ARCH_GENERATION.get(arch) if rtx else None
        bus, clock = _number(device.get("memory_bus_bits")), _number(device.get("memory_clock_max_mhz"))
        laptop_name = re.search(r"\blaptop\b|\bmobile\b|\bmax-q\b", name, re.I) is not None
        laptop = True if laptop_name or power.get("battery") is True else (False if power.get("battery") is False
                                                                            else None)
        vram_mb = _number(device.get("memory_total_mb")) or _number(adapter.get("dedicated_vram_mb"))
        gpus.append({
            "id": ident.get("id"), "luid": ident.get("luid"), "kind": ident.get("kind"), "class": ident.get("class"),
            "dedicated_mb": ident.get("dedicated_mb"), "shared_mb": ident.get("shared_mb"),
            "name": name, "vendor": vendor, "vendor_id": adapter.get("vendor_id"),
            "device_id": adapter.get("device_id"),
            "vram_gb": round(vram_mb / 1024, 1) if vram_mb else None,
            "driver": adapter.get("driver_nvidia") or nvml.get("driver") or adapter.get("driver_umd"),
            "driver_umd": adapter.get("driver_umd"),
            "feature_level": d3d.get("feature_level"), "shader_model": d3d.get("shader_model"),
            "mesh_shaders": d3d.get("mesh_shader_tier"), "raytracing_tier": d3d.get("raytracing_tier"),
            "wave_lanes": d3d.get("wave_lanes"), "enhanced_barriers": d3d.get("enhanced_barriers"),
            "gpu_upload_heap": d3d.get("gpu_upload_heap"), "vrs_tier": d3d.get("vrs_tier"),
            "d3d12_error": d3d.get("error"),
            "architecture": arch, "compute_capability": device.get("compute_capability"),
            "generation": generation, "rtx": rtx,
            "dlss": bool(rtx and arch in ARCH_GENERATION),
            "dlss_frame_generation": bool(rtx and arch in ("ada", "blackwell")),
            "memory_bus_bits": int(bus) if bus else None,
            "bandwidth_gbs": round(bus * clock * 2 / 8 / 1000) if bus and clock else None,
            "pcie": (f"PCIe {device['pcie_gen_max']}.0 x{device['pcie_width_max']}"
                     if device.get("pcie_gen_max") and device.get("pcie_width_max") else None),
            "laptop": laptop,
            "laptop_why": (Msg('card name') if laptop_name else (Msg('has a battery') if power.get("battery") else None)),
            "outputs": len(adapter.get("outputs") or []),
        })
    # By its id, never by its name: two cards of one model, or of one name, stay two.
    main = next((g for g in gpus if selected and g["id"] == selected), None)
    if main is None:
        picked = machine.default_adapter(known)
        main = next((g for g in gpus if picked is not None and g["id"] == picked["id"]), None)
    features = raw.get("cpu_features") if isinstance(raw.get("cpu_features"), dict) else {}
    cpu = {"name": facts.get("cpu") or None, "cores": facts.get("cores"), "threads": facts.get("threads"),
           "avx2": features.get("avx2"), "avx512f": features.get("avx512f")}
    ram = {"total_gb": facts.get("ram_gb"), "free_gb": facts.get("ram_free_gb"),
           "commit_limit_gb": facts.get("commit_limit_gb"), "commit_free_gb": facts.get("commit_free_gb")}
    drives = [d for d in raw.get("drives") or [] if isinstance(d, dict)]
    displays = [d for d in raw.get("displays") or [] if isinstance(d, dict)]
    caps = {"gpu": main, "gpus": gpus, "cpu": cpu, "ram": ram, "drives": drives, "displays": displays,
            "power": power, "nvml_driver": nvml.get("driver"), "errors": dict(raw.get("errors") or {}),
            "read_at": raw.get("read_at")}
    if dxgi.get("error"):
        caps["errors"]["dxgi"] = dxgi["error"]
    if nvml.get("error") and any(g["vendor"] == "nvidia" for g in gpus):
        caps["errors"]["nvml"] = nvml["error"]
    caps["requirements"] = requirements(caps)
    return caps


def requirements(caps: dict, agility: bool = False) -> list[dict]:
    """The runtime's needs (NEED_SHADER_MODEL and d3d12/README.md), each {id, label, ok (True/False/None), value}."""
    gpu = caps.get("gpu") or {}
    cpu = caps.get("cpu") or {}
    rows = []
    machine = (os.environ.get("PROCESSOR_ARCHITEW6432") or os.environ.get("PROCESSOR_ARCHITECTURE") or "").upper()
    rows.append({"id": "x64", "label": "Windows x64", "ok": (machine in ("AMD64", "X64")) if machine else None,
                 "value": machine or None})
    avx2 = cpu.get("avx2")
    rows.append({"id": "avx2", "label": Msg('Processor with AVX2'), "ok": avx2 if isinstance(avx2, bool) else None,
                 "value": Msg('present', 1) if avx2 else (Msg('no') if avx2 is False else None)})
    model = _version_tuple(gpu.get("shader_model"))
    sm_ok = None if model is None else (model >= NEED_SHADER_MODEL or agility)
    rows.append({"id": "shader_model", "label": Msg('Direct3D 12, shader model 6.6'), "ok": sm_ok,
                 "value": gpu.get("shader_model"),
                 "note": (Msg('system Direct3D 12 is below 6.6: D3D12\\D3D12Core.dll is needed next to leonida.exe (d3d12\\Get-D3D12.cmd)')) if model is not None and model < NEED_SHADER_MODEL else None})
    mesh = gpu.get("mesh_shaders")
    rows.append({"id": "mesh_shaders", "label": Msg('Mesh shaders'), "ok": (mesh is not None) if gpu else None,
                 "value": tr('tier {0}', (mesh)) if mesh else (Msg('no') if gpu else None)})
    return rows


def _fps_judder(cap: int, refresh: int | None) -> bool:
    """Whether a frame cap lands unevenly on a screen of this refresh rate (each frame on a different number of
    refreshes: the judder Play-VIctory.cmd's note of 2026-12-05 describes on 60 Hz)."""
    return bool(cap and refresh and refresh % cap != 0)


def explain_for(facts: dict | None, caps: dict | None, play_build: bool | None = None,
                ram_gb: float | None = None) -> dict:
    """Auto Detect & Optimize: the profile for this PC, and why, from what the probe read (never from a promise of
    frame rates: only the RTX 3060 12 GB with 32 GB has measured runs). {profile, tier, name, reason, measured,
    factors: [{label, value, effect, tone}], blockers: [str], warnings: [str], suggest: {fps_cap?}}."""
    facts = facts if isinstance(facts, dict) else {}
    caps = caps if isinstance(caps, dict) else {}
    gpu = caps.get("gpu") or {}
    factors: list = []
    blockers: list = []
    warns: list = []
    suggest: dict = {}
    if ram_gb is None:
        ram_gb = _number((caps.get("ram") or {}).get("total_gb")) or _number(facts.get("ram_gb"))
    name = gpu.get("name") or None
    vram = _number(gpu.get("vram_gb"))

    for row in caps.get("requirements") or requirements(caps):
        if row["ok"] is False:
            blockers.append(f"{row['label']}: {row.get('value') or Msg('no')}" +
                            (f" — {row['note']}" if row.get("note") else "") + ".")

    # The card.
    if not name:
        profile, why = "performance", Msg('graphics card not detected: the lightest profile')
        factors.append({"label": Msg('Graphics card'), "value": None, "effect": why, "tone": "warn"})
    else:
        gen = gpu.get("generation")
        arch = gpu.get("architecture")
        what = ", ".join(part for part in (gen, (arch or "").capitalize() or None,
                                           tr('{0} GB', (gb_text(vram, 0))) if vram else None) if part)
        if gpu.get("vendor") != "nvidia" or not gpu.get("dlss"):
            factors.append({"label": "DLSS", "value": Msg('no'),
                            "effect": (Msg('DLSS works only on NVIDIA RTX (tensor cores): the picture will be stretched without anti-aliasing')), "tone": "bad"})
        if vram is None:
            profile, why = "performance", Msg('video memory size not read: the lightest profile')
        elif vram < SMALL_CARD_GB:
            profile = "performance"
            why = (tr('{0} GB of video memory is less than {1}: the runtime takes the small card path (play-nvidia.ps1), the lightest set is needed', (gb_text(vram, 0)), (gb_text(SMALL_CARD_GB, 0))))
        elif vram < 10:
            profile = "lite"
            why = (tr('{0} GB of video memory: the play set takes up to {1} GB of the card before the first texture (start-checks.ps1), little is left — "Light graphics"', (gb_text(vram, 0)), (gb_text(VRAM_PLAY_SET_GB))))
        elif ram_gb is not None and ram_gb < 30:
            profile = "lite"
            why = (tr('{0} GB of RAM: Series S takes about 27 GB of committable memory (RAM plus page file) — a lighter profile', (gb_text(ram_gb, 0))))
        elif (gpu.get("architecture") in ("ampere", "ada", "blackwell") and gpu.get("dlss") and vram >= 11
              and _reference_card(gpu)):
            # The card the two RTX 3060 profiles were measured on, and only that card: no other one is ever given a
            # profile or a text of this card's name (machine.is_reference).
            if play_build:
                profile = "rtx3060-next"
                why = (tr("{0}: the RTX-optimized profile is this project's RTX 3060 12 GB reference (-Preset rtx3060-next, like Play-VIctory.cmd)", (what)))
            else:
                profile = "rtx3060"
                why = (tr('{0}: the RTX 3060 12 GB profile (-Preset rtx3060-12gb); the RTX-optimized one needs the play build (d3d12\\target\\play)', (what)))
        elif gpu.get("dlss") and vram >= 11:
            profile = "balanced"
            why = (tr('{0}: there are no measurements for this card, so the game\'s medium set ("Balanced") with DLSS is the starting point', (what)))
        else:
            profile = "balanced"
            why = tr('{0}: the game\'s medium set ("Balanced")', (what))
        factors.append({"label": Msg('Graphics card'), "value": name + (f" ({what})" if what else ""), "effect": why,
                        "tone": "ok" if profile in ("rtx3060-next", "rtx3060", "balanced") else "warn"})
        if gpu.get("bandwidth_gbs"):
            factors.append({"label": Msg('Memory bandwidth'),
                            "value": tr('{0} GB/s ({1} bit)', (gpu['bandwidth_gbs']), (gpu.get('memory_bus_bits'))),
                            "effect": Msg('from NVML (bus × memory clock); does not affect the profile choice'), "tone": None})
        if gpu.get("laptop"):
            suggest["fps_cap"] = 30
            factors.append({"label": Msg('Laptop'), "value": Msg('yes (') + str(gpu.get("laptop_why") or "") + ")",
                            "effect": (Msg('a 30 fps limit is suggested: less heat and noise; plug in the charger')), "tone": "warn"})
        if gpu.get("dlss_frame_generation") is False and gpu.get("dlss"):
            factors.append({"label": Msg('DLSS frame generation', 1), "value": Msg('no'),
                            "effect": Msg('RTX 40/50 is needed (Ada or Blackwell by NVML): not suggested'), "tone": None})

    measured = profile in ("rtx3060-next", "rtx3060") and _reference_card(gpu)
    if not measured:
        factors.append({"label": Msg('Measurements'), "value": Msg('none for this card'),
                        "effect": (Msg('the frame rate is not promised: on the measured reference PC the frame is bound by one CPU thread, so watch the scene FPS on the "Monitoring" page')),
                        "tone": "warn"})

    # The processor and the memory.
    cpu = caps.get("cpu") or {}
    threads = cpu.get("threads") or facts.get("threads")
    if threads:
        factors.append({"label": Msg('Processor'), "value": tr('{0}, {1} cores / {2} threads', (cpu.get('name') or facts.get('cpu') or '—'), (cpu.get('cores') or facts.get('cores') or '—'), (threads)),
                        "effect": tr('shader preparation: up to {0} build processes', (safe_workers(threads, facts))),
                        "tone": None})
    if ram_gb is not None:
        tone = "ok" if ram_gb >= 30 else "bad"
        factors.append({"label": Msg('RAM'), "value": tr('{0} GB', (gb_text(ram_gb, 0))),
                        "effect": (Msg('Series S: about 27 GB of committable memory per launch; Series X (34 GB) only with 48 GB or more')) if ram_gb < 48 else Msg('enough for Series X too (about 34 GB)'),
                        "tone": tone})

    # Drives and screens.
    for drive in caps.get("drives") or []:
        free = _number(drive.get("free_gb"))
        if drive.get("kind") == "hdd":
            warns.append(tr('Drive {0} is a hard disk (HDD): if the game or the cache is on it, the world will load with delays. An SSD or NVMe is better.', (drive.get('drive'))))
        if free is not None and free < CACHE_DISK_LOW_GB:
            warns.append(tr('Drive {0} has {1} GB free: the shader cache needs from 1.5 GB on the first launch and more with each new place (start-checks.ps1).', (drive.get('drive')), (gb_text(free))))
    displays = caps.get("displays") or []
    primary = next((d for d in displays if d.get("primary")), displays[0] if displays else None)
    if primary:
        refresh = primary.get("refresh_hz")
        factors.append({"label": Msg('Display'), "value": tr('{0}×{1}, {2} Hz', (primary.get('width')), (primary.get('height')), (refresh)),
                        "effect": Msg('Series S output is 1920×1080; in fullscreen the runtime scales it itself'),
                        "tone": None})
        for cap in (40, 30):
            if _fps_judder(cap, refresh):
                warns.append(tr("A {0} fps limit fits {1} Hz unevenly (judder): choose a divisor of the screen's refresh rate.", (cap), (refresh)))
                break
    tier = PROFILE_TIERS.get(profile, profile)
    reason = why[:1].upper() + why[1:] + "."
    return {"profile": profile, "tier": tier, "name": PROFILE_NAMES.get(profile, profile), "reason": reason,
            "measured": measured, "factors": factors, "blockers": blockers, "warnings": warns, "suggest": suggest}


def safe_workers(threads: int | None, facts: dict | None = None) -> int:
    """How many shader build processes a preparation may start with: two logical processors kept for Windows and
    the launcher, at most 14 (the Shader Center's limit), and the Shader Center governor's own commit rule (READ IN
    CODE, shaders.py Governor: a build process takes up to 0.9 GB, jobs = (commit free - 3 GB) / 1 GB)."""
    count = max(1, min(14, int(threads or 1) - 2))
    free = _number((facts or {}).get("commit_free_gb"))
    if free is not None:
        count = max(1, min(count, int((free - 3.0) // 1.0)))
    return count


# ---------------------------------------------------------------- the registry and Windows (ctypes)

class Registry:
    """HKEY_LOCAL_MACHINE read through winreg. build_facts takes any object with these two methods (tests hand it a
    dict-backed fake)."""

    def values(self, path: str, names: tuple) -> dict:
        """{name: value} of the values of `names` the key has; {} when the key cannot be opened."""
        import winreg
        found = {}
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, path) as key:
                for name in names:
                    try:
                        found[name] = winreg.QueryValueEx(key, name)[0]
                    except OSError:
                        continue
        except OSError:
            return {}
        return found

    def subkeys(self, path: str) -> list[str]:
        import winreg
        names = []
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, path) as key:
                index = 0
                while True:
                    try:
                        names.append(winreg.EnumKey(key, index))
                    except OSError:
                        break
                    index += 1
        except OSError:
            return []
        return names


class _ProcessorTimes(ctypes.Structure):    # SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION
    _fields_ = [("IdleTime", ctypes.c_int64), ("KernelTime", ctypes.c_int64), ("UserTime", ctypes.c_int64),
                ("DpcTime", ctypes.c_int64), ("InterruptTime", ctypes.c_int64), ("InterruptCount", ctypes.c_uint32)]


class _UnicodeString(ctypes.Structure):
    _fields_ = [("Length", ctypes.c_ushort), ("MaximumLength", ctypes.c_ushort), ("Buffer", ctypes.c_void_p)]


class _ProcessInformation(ctypes.Structure):    # SYSTEM_PROCESS_INFORMATION as winternl.h documents it
    _fields_ = [("NextEntryOffset", ctypes.c_ulong), ("NumberOfThreads", ctypes.c_ulong),
                ("Reserved1", ctypes.c_byte * 48), ("ImageName", _UnicodeString), ("BasePriority", ctypes.c_long),
                ("UniqueProcessId", ctypes.c_void_p), ("Reserved2", ctypes.c_void_p), ("HandleCount", ctypes.c_ulong),
                ("SessionId", ctypes.c_ulong), ("Reserved3", ctypes.c_void_p), ("PeakVirtualSize", ctypes.c_size_t),
                ("VirtualSize", ctypes.c_size_t), ("Reserved4", ctypes.c_ulong),
                ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                ("Reserved5", ctypes.c_void_p), ("QuotaPagedPoolUsage", ctypes.c_size_t),
                ("Reserved6", ctypes.c_void_p), ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t),
                ("PrivatePageCount", ctypes.c_size_t), ("Reserved7", ctypes.c_int64 * 6)]


_dll_lock = threading.Lock()
_dlls: dict = {}


def _ntdll():
    with _dll_lock:
        if "ntdll" not in _dlls:
            dll = ctypes.WinDLL("ntdll")
            dll.NtQuerySystemInformation.argtypes = [ctypes.c_ulong, ctypes.c_void_p, ctypes.c_ulong,
                                                     ctypes.POINTER(ctypes.c_ulong)]
            dll.NtQuerySystemInformation.restype = ctypes.c_long
            _dlls["ntdll"] = dll
        return _dlls["ntdll"]


def cpu_times() -> list[tuple[int, int, int]] | None:
    """(idle, kernel, user) tick counters of each logical processor (kernel includes idle); None where they cannot be
    read."""
    if not common.WINDOWS:
        return None
    count = max(os.cpu_count() or 1, 1)
    buffer = (_ProcessorTimes * max(count, 64))()
    written = ctypes.c_ulong(0)
    status = _ntdll().NtQuerySystemInformation(8, ctypes.byref(buffer), ctypes.sizeof(buffer), ctypes.byref(written))
    if status != 0 or written.value < ctypes.sizeof(_ProcessorTimes):
        return None
    filled = written.value // ctypes.sizeof(_ProcessorTimes)
    return [(buffer[i].IdleTime, buffer[i].KernelTime, buffer[i].UserTime) for i in range(filled)]


def process_rows() -> tuple[list[dict], str]:
    """Every process with its private bytes and working set, in MiB: ([{name, pid, private_mb, ws_mb}], source).
    One NtQuerySystemInformation call (a few milliseconds, no process is opened); `tasklist` (working set only) when
    it fails; ([], "none") off Windows."""
    if not common.WINDOWS:
        return [], "none"
    try:
        size = 1 << 20
        for _attempt in range(6):
            buffer = ctypes.create_string_buffer(size)
            needed = ctypes.c_ulong(0)
            status = _ntdll().NtQuerySystemInformation(5, buffer, size, ctypes.byref(needed)) & 0xFFFFFFFF
            if status == 0:
                break
            if status != 0xC0000004:        # STATUS_INFO_LENGTH_MISMATCH: a bigger buffer; anything else: give up
                raise OSError(f"NtQuerySystemInformation: 0x{status:08X}")
            size = max(size * 2, needed.value + (1 << 16))
        else:
            raise OSError("NtQuerySystemInformation: the list kept growing")
        base = ctypes.addressof(buffer)
        rows, offset, mib = [], 0, 1024 * 1024
        while offset + ctypes.sizeof(_ProcessInformation) <= size:
            entry = _ProcessInformation.from_address(base + offset)
            image = entry.ImageName
            name = ctypes.wstring_at(image.Buffer, image.Length // 2) if image.Buffer and image.Length else ""
            rows.append({"name": name, "pid": int(entry.UniqueProcessId or 0),
                         "private_mb": round(entry.PagefileUsage / mib, 1), "ws_mb": round(entry.WorkingSetSize / mib, 1)})
            if not entry.NextEntryOffset:
                break
            offset += entry.NextEntryOffset
        return rows, "ntquery"
    except (OSError, ValueError, ctypes.ArgumentError):
        code, out = common.quiet_run(["tasklist", "/FO", "CSV", "/NH"], timeout=15)
        return (parse_tasklist_csv(out), "tasklist") if code == 0 else ([], "none")


def cpu_topology() -> tuple[int, int] | None:
    """(cores, logical processors) from GetLogicalProcessorInformation; None where it cannot be asked."""
    if not common.WINDOWS:
        return None
    from ctypes import wintypes
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    function = kernel32.GetLogicalProcessorInformation
    function.argtypes = [ctypes.c_void_p, ctypes.POINTER(wintypes.DWORD)]
    function.restype = wintypes.BOOL
    size = wintypes.DWORD(0)
    function(None, ctypes.byref(size))
    if not size.value:
        return None
    buffer = ctypes.create_string_buffer(size.value)
    if not function(buffer, ctypes.byref(size)):
        return None
    entry = 32 if ctypes.sizeof(ctypes.c_void_p) == 8 else 24     # SYSTEM_LOGICAL_PROCESSOR_INFORMATION
    cores = threads = 0
    raw = buffer.raw
    for offset in range(0, size.value - entry + 1, entry):
        mask = int.from_bytes(raw[offset:offset + ctypes.sizeof(ctypes.c_void_p)], "little")
        relationship = int.from_bytes(raw[offset + ctypes.sizeof(ctypes.c_void_p):
                                          offset + ctypes.sizeof(ctypes.c_void_p) + 4], "little")
        if relationship == 0:       # RelationProcessorCore
            cores += 1
            threads += bin(mask).count("1")
    return (cores, threads) if cores else None


def display_adapters() -> set[str] | None:
    """The names of the display adapters Windows has now (EnumDisplayDevicesW), case-folded: the class key of the
    registry also keeps cards that were taken out. None where it cannot be asked."""
    if not common.WINDOWS:
        return None
    from ctypes import wintypes

    class DisplayDevice(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("DeviceName", wintypes.WCHAR * 32), ("DeviceString", wintypes.WCHAR * 128),
                    ("StateFlags", wintypes.DWORD), ("DeviceID", wintypes.WCHAR * 128),
                    ("DeviceKey", wintypes.WCHAR * 128)]

    user32 = ctypes.WinDLL("user32")
    function = user32.EnumDisplayDevicesW
    function.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD]
    function.restype = wintypes.BOOL
    names = set()
    for index in range(64):
        device = DisplayDevice()
        device.cb = ctypes.sizeof(device)
        if not function(None, index, ctypes.byref(device), 0):
            break
        if device.DeviceString.strip():
            names.add(device.DeviceString.strip().casefold())
    return names


def fixed_drives() -> list[dict] | None:
    """The PC's fixed drives as [{drive, free_gb, gb}] (the core's facts shape); None where it cannot be asked."""
    if not common.WINDOWS or not hasattr(os, "listdrives"):
        return None
    kernel32 = ctypes.WinDLL("kernel32")
    kernel32.GetDriveTypeW.argtypes = [ctypes.c_wchar_p]
    kernel32.GetDriveTypeW.restype = ctypes.c_uint
    drives, gib = [], 1024 ** 3
    for root in os.listdrives():
        if kernel32.GetDriveTypeW(root) != 3:      # DRIVE_FIXED
            continue
        try:
            usage = shutil.disk_usage(root)
        except OSError:
            continue
        drives.append({"drive": root[:2].upper(), "free_gb": round(usage.free / gib, 2), "gb": round(usage.total / gib, 2)})
    return drives


def smi_path() -> str | None:
    """nvidia-smi.exe of the NVIDIA driver; None when there is none (not an NVIDIA card, or not Windows)."""
    found = shutil.which("nvidia-smi")
    if found:
        return found
    if common.WINDOWS:
        for path in (os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32", "nvidia-smi.exe"),
                     os.path.join(os.environ.get("ProgramFiles", r"C:\Program Files"), "NVIDIA Corporation", "NVSMI",
                                  "nvidia-smi.exe")):
            if os.path.isfile(path):
                return path
    return None


def _file_size(path: str) -> int | None:
    try:
        return os.path.getsize(path)
    except OSError:
        return None


# ---------------------------------------------------------------- the facts

def _memory_size(values: dict) -> int | None:
    """The card's memory in bytes from its class key: qwMemorySize (64-bit), else MemorySize (32-bit: 4 GB at most)."""
    for name in ("HardwareInformation.qwMemorySize", "HardwareInformation.MemorySize"):
        value = values.get(name)
        if isinstance(value, (bytes, bytearray)) and value:
            value = int.from_bytes(bytes(value[:8]), "little")
        if isinstance(value, int) and not isinstance(value, bool) and value > 0:
            return value
    return None


def _vendor(name: str) -> str:
    low = name.casefold()
    if "nvidia" in low or "geforce" in low or "quadro" in low:
        return "nvidia"
    if "amd" in low or "radeon" in low:
        return "amd"
    return "intel" if "intel" in low else "other"


def build_facts(reg, memory: dict | None = None, topology: tuple | None = None, smi: list | None = None,
                displays: set | None = None, drives: list | None = None, page_size=_file_size,
                nvidia_driver=None, now: float | None = None) -> dict:
    """This PC's facts in the shape of core.read_facts, from the sources given (each may be None: what it would have
    said is then left out or None), plus extras: cpu_mhz, cores_source, page_mode, page files with how they grow,
    gpus with their memory and NVIDIA's driver number, nvidia (nvidia-smi's own account), os, source, read_at."""
    gib = 1024 ** 3
    facts: dict = {"source": "fast", "read_at": time.time() if now is None else now}
    cpu = reg.values(CPU_KEY, ("ProcessorNameString", "~MHz"))
    facts["cpu"] = re.sub(r"\s+", " ", str(cpu.get("ProcessorNameString") or "")).strip()
    facts["cpu_mhz"] = cpu.get("~MHz") if isinstance(cpu.get("~MHz"), int) else None
    if topology:
        facts["cores"], facts["threads"] = int(topology[0]), int(topology[1])
    else:
        facts["cores"], facts["threads"] = None, os.cpu_count()

    if memory:
        facts["ram_gb"] = round(memory["ram_total_mb"] / 1024, 2)
        facts["ram_free_gb"] = round(memory["ram_free_mb"] / 1024, 2)
        facts["commit_limit_gb"] = round(memory["commit_limit_mb"] / 1024, 2)
        facts["commit_free_gb"] = round(memory["commit_free_mb"] / 1024, 2)
    else:
        facts.update(ram_gb=None, ram_free_gb=None, commit_limit_gb=None, commit_free_gb=None)

    settings = reg.values(MEMORY_KEY, ("PagingFiles", "ExistingPageFiles"))
    mode, configured = parse_paging_files(settings.get("PagingFiles"))
    by_drive = {f["drive"]: f for f in configured}
    existing = settings.get("ExistingPageFiles")
    existing = [existing] if isinstance(existing, str) else (existing if isinstance(existing, list) else [])
    pages = []
    for raw in existing:
        if not isinstance(raw, str) or not raw.strip():
            continue
        path = re.sub(r"^\\\?\?\\", "", raw.strip())
        drive = path[:2].upper() if path[1:2] == ":" else ""
        size = page_size(path) if page_size else None
        setting = by_drive.get(drive)
        pages.append({"path": path, "drive": drive, "gb": round(size / gib, 2) if size is not None else None,
                      "grows": True if mode == "auto" or setting is None else setting["grows"],
                      "min_gb": round(setting["min_mb"] / 1024, 2) if setting and setting["min_mb"] is not None else None,
                      "max_gb": round(setting["max_mb"] / 1024, 2) if setting and setting["max_mb"] is not None else None})
    facts["page_auto"] = mode == "auto"
    facts["page_mode"] = mode
    facts["page_files"] = pages

    gpus = []
    for sub in reg.subkeys(GPU_CLASS):
        if not re.fullmatch(r"\d{4}", sub):
            continue
        values = reg.values(GPU_CLASS + "\\" + sub, ("DriverDesc", "DriverVersion", "HardwareInformation.qwMemorySize",
                                                     "HardwareInformation.MemorySize"))
        name = values.get("DriverDesc")
        if not isinstance(name, str) or not name.strip():
            continue
        size = _memory_size(values)
        driver = values.get("DriverVersion") if isinstance(values.get("DriverVersion"), str) else ""
        gpus.append({"name": name.strip(), "driver": driver, "vram_gb": round(size / gib, 2) if size else None,
                     "vendor": _vendor(name)})
    if displays:
        present = [card for card in gpus if card["name"].casefold() in displays]
        gpus = present or gpus      # names that do not match at all: keep what the registry has
    cards = []
    for card in gpus:               # one entry a card name (a card's key can be there twice after a driver update)
        if not any(c["name"] == card["name"] and c["driver"] == card["driver"] for c in cards):
            cards.append(card)
    gpus = cards
    nvidia = None
    for row in sorted(smi or [], key=lambda r: (-(r.get("memory_mb") or 0), r.get("index", 0))):
        match = next((card for card in gpus if card["name"].casefold() == row["name"].casefold()), None)
        if match is None:
            match = {"name": row["name"], "driver": "", "vram_gb": None, "vendor": "nvidia"}
            gpus.append(match)
        if row.get("memory_mb"):
            match["vram_gb"] = round(row["memory_mb"] / 1024, 2)
        if row.get("driver"):
            match["driver_nvidia"] = row["driver"]
        match["smi_index"] = row.get("index")
        if nvidia is None:
            nvidia = {"index": row.get("index"), "name": row["name"], "driver": row.get("driver") or None,
                      "memory_mb": row.get("memory_mb")}
    for card in gpus:
        if card["vendor"] == "nvidia" and not card.get("driver_nvidia") and card["driver"] and nvidia_driver:
            card["driver_nvidia"] = nvidia_driver(card["driver"])
    gpus.sort(key=lambda c: (c["vendor"] != "nvidia", -(c["vram_gb"] or 0)))
    facts["gpus"] = gpus
    facts["nvidia"] = nvidia
    facts["vram_gb"] = max((c["vram_gb"] for c in gpus if c["vram_gb"]), default=None)
    facts["vram_used_gb"] = None
    facts["drives"] = drives if drives is not None else []

    system = reg.values(OS_KEY, ("ProductName", "DisplayVersion", "CurrentBuild", "CurrentBuildNumber"))
    build = str(system.get("CurrentBuild") or system.get("CurrentBuildNumber") or "")
    name = str(system.get("ProductName") or "Windows")
    if build.isdigit() and int(build) >= 22000:     # Windows 11 still calls itself "Windows 10" in ProductName
        name = name.replace("Windows 10", "Windows 11")
    facts["os"] = {"name": name, "version": str(system.get("DisplayVersion") or ""), "build": build}
    return facts


def facts_usable(facts: object) -> bool:
    """Whether a facts dict says enough to be used (the processor and the RAM at least)."""
    return isinstance(facts, dict) and bool(facts.get("cpu")) and _number(facts.get("ram_gb")) is not None


def read_smi_facts(path: str | None) -> list[dict] | None:
    """nvidia-smi's own account of the NVIDIA cards (one short call); None when there is no nvidia-smi or it failed."""
    if not path:
        return None
    code, out = common.quiet_run([path, "--query-gpu=" + ",".join(SMI_FACT_FIELDS), "--format=csv,noheader,nounits"],
                                 timeout=10)
    return parse_smi_facts(out) if code == 0 else None


# ---------------------------------------------------------------- warnings

def page_file_line(facts: dict, need_gb: float) -> str | None:
    """The warning of a page file Windows grows while commit is short of what a run needs: it grows during the game
    and that stutters. None when it does not apply."""
    free = _number(facts.get("commit_free_gb"))
    pages = [p for p in facts.get("page_files") or [] if isinstance(p, dict)]
    grows = facts.get("page_auto") or any(p.get("grows") for p in pages)
    if free is None or free >= need_gb or not grows or not pages:
        return None
    return (tr('The page file is managed by Windows and is now smaller than the game needs ({0} GB of committable memory free of the {1} needed): it will grow during play, and that causes hitches. A fixed size is set in Windows by hand (System → About → Advanced system settings → Performance → Virtual memory); the launcher does not change it.', (gb_text(free)), (gb_text(need_gb, 0))))


def programs_line(programs: list[dict], top: int = 5, least_mb: float = 300.0) -> str | None:
    """"What could be closed": the programs that hold the most memory now (Windows' own and the game left out).
    Informational: the launcher closes nothing."""
    chosen = [p for p in programs if p.get("kind") == "program" and (p.get("private_mb") or p.get("ws_mb") or 0) >= least_mb]
    if not chosen:
        return None
    parts = []
    for program in chosen[:top]:
        size = program.get("private_mb") if program.get("private_mb") is not None else program.get("ws_mb")
        count = program.get("count", 1)
        many = (f" ({count} {plural_ru(count, *pl('process|processes', 1))})" if isinstance(count, int)
                and count > 1 else "")
        parts.append(tr('{0}{1} {2} GB', (program['name']), (many), (gb_text(size / 1024))))
    return (Msg('What can be closed: the most memory now is used by ') + ", ".join(parts) +
            Msg('. The launcher closes nothing: close what you do not need during play yourself.'))


def warnings_for(core, base: dict | None, settings: dict, console: str, memory: dict | None, drives: list | None,
                 vram_used_mb: float | None, programs: list[dict]) -> list[str]:
    """What stands in the way of a start: core.facts_warnings on fresh memory, drive and card numbers, then the
    page file that grows, then (when memory is short) the programs that hold the most."""
    console = console if console in CONSOLES else "series-s"
    fresh = dict(base or {})
    if memory:
        fresh.update(ram_gb=memory["ram_total_mb"] / 1024, ram_free_gb=memory["ram_free_mb"] / 1024,
                     commit_limit_gb=memory["commit_limit_mb"] / 1024, commit_free_gb=memory["commit_free_mb"] / 1024)
    if drives is not None:
        fresh["drives"] = drives
    if vram_used_mb is not None:
        fresh["vram_used_gb"] = vram_used_mb / 1024
    if not fresh or _number(fresh.get("commit_free_gb")) is None:
        return []
    need_commit = getattr(core, "NEED_COMMIT_GB", NEED_COMMIT_GB).get(console, NEED_COMMIT_GB[console])
    need_ram = getattr(core, "NEED_RAM_GB", NEED_RAM_GB).get(console, NEED_RAM_GB[console])
    lines = [launcher_words(line) for line in core.facts_warnings(fresh, settings, console)]
    page = page_file_line(fresh, need_commit)
    if page:
        lines.append(page)
    short = (_number(fresh.get("commit_free_gb")) or 0) < need_commit or (_number(fresh.get("ram_free_gb")) or 0) < need_ram
    if short:
        line = programs_line(programs)
        if line:
            lines.append(line)
    return lines


def memory_advice(memory: dict | None, console: str, game_runs: bool) -> str:
    """The line under the "who holds memory" table."""
    need_commit, need_ram = NEED_COMMIT_GB[console], NEED_RAM_GB[console]
    head = (tr('The game ({0}) needs about {1} GB of free committable memory (RAM plus page file) and {2} GB of free RAM.', (CONSOLE_NAMES[console]), (gb_text(need_commit, 0)), (gb_text(need_ram, 0))))
    tail = Msg(' The launcher closes nothing and does not change the page file.')
    if not memory:
        return head + tail
    # To the tenth they are shown with, as the core compares them: 16.98 GB of 17 is "17,0", which is enough.
    commit, ram = round(memory["commit_free_mb"] / 1024, 1), round(memory["ram_free_mb"] / 1024, 1)
    now = tr(' Now {0} GB of committable memory and {1} GB of RAM are free', (gb_text(commit)), (gb_text(ram)))
    if game_runs:
        return head + now + Msg(' — already with the memory of the running game.') + tail
    missing = round(max(need_commit - commit, need_ram - ram), 1)
    if missing > 0:
        return head + now + tr(': about {0} GB short. Close the programs from the list that you do not need during play yourself.', (gb_text(missing))) + tail
    return head + now + Msg(': that is enough.') + tail


# ---------------------------------------------------------------- the sampler

class Sampler:
    """The once-a-second sampler and its nvidia-smi child. One per running launcher (start(ctx) makes it)."""

    def __init__(self, ctx, spawn: bool = True, status_path: str | None = None):
        self.ctx = ctx
        self.spawn = spawn
        self.status_path = status_path
        self.lock = threading.Lock()
        self.samples: collections.deque = collections.deque(maxlen=HISTORY)
        self.latest: dict | None = None
        self.stopping = threading.Event()
        self.thread: threading.Thread | None = None
        self._cpu_before = None
        self._gpu: dict = {}            # index -> (monotonic time, reading)
        self._gpu_main: int | None = None
        self._smi = smi_path() if spawn else None
        self._smi_why = None if self._smi else (WHY_NO_SMI if spawn else WHY_TEST)
        self._child: subprocess.Popen | None = None
        self._child_lock = threading.Lock()
        self._restart_at = 0.0
        self._failures = 0

    # ---- the nvidia-smi child

    def _start_child(self) -> None:
        if not self._smi or self.stopping.is_set():
            return
        command = [self._smi, "--query-gpu=" + ",".join(SMI_FIELDS), "--format=csv,noheader,nounits", "-l", "1"]
        try:
            child = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                     stdin=subprocess.DEVNULL, creationflags=common.NO_WINDOW)
        except OSError as err:
            self._child_failed(tr('nvidia-smi did not start: {0}', (err.strerror or err)))
            return
        common.kill_with_launcher(child)    # it polls the card every second: it must end with the launcher
        with self._child_lock:
            self._child = child
        threading.Thread(target=self._read_child, args=(child,), name="cognac-nvidia-smi", daemon=True).start()

    def _read_child(self, child: subprocess.Popen) -> None:
        try:
            for raw in child.stdout:
                reading = parse_smi_line(raw.decode("utf-8", errors="replace"))
                if reading is None:
                    continue
                with self.lock:
                    self._gpu[reading["index"]] = (time.monotonic(), reading)
                    self._failures = 0
                    self._smi_why = None
        except (OSError, ValueError):
            pass

    def _child_failed(self, why: str) -> None:
        delay = SMI_RESTART[min(self._failures, len(SMI_RESTART) - 1)]
        self._failures += 1
        self._restart_at = time.monotonic() + delay
        with self.lock:
            self._smi_why = tr('{0}; next try in {1} s', (why), (int(delay)))

    def _watch_child(self) -> None:
        """Starts the child when due, and notices one that ended."""
        if not self._smi:
            return
        with self._child_lock:
            child = self._child
        if child is None:
            if time.monotonic() >= self._restart_at:
                self._start_child()
            return
        code = child.poll()
        if code is not None:
            with self._child_lock:
                self._child = None
            self._child_failed(tr('nvidia-smi exited (code {0})', (code)))

    def _stop_child(self) -> None:
        with self._child_lock:
            child, self._child = self._child, None
        if child is None:
            return
        try:
            child.terminate()
            child.wait(timeout=3)
        except (OSError, subprocess.TimeoutExpired):
            try:
                child.kill()
            except OSError:
                pass
        try:
            if child.stdout:
                child.stdout.close()
        except OSError:
            pass

    # ---- one sample

    def gpu_reading(self) -> tuple[dict | None, str | None]:
        """The main NVIDIA card's last reading if it is fresh, else (None, why)."""
        with self.lock:
            readings = dict(self._gpu)
            why = self._smi_why
        if not readings:
            return None, why or WHY_SMI_WAIT
        main = self._gpu_main if self._gpu_main in readings else None
        if main is None:
            main = max(readings, key=lambda i: ((readings[i][1].get("vram_total_mb") or 0), -i))
        at, reading = readings[main]
        if time.monotonic() - at > GPU_STALE:
            return None, why or WHY_SMI_STALE
        return reading, None

    def read_status(self) -> dict | None:
        """The live run's status: the runner's last "status" event or the status file, whichever is newer."""
        core = self.ctx.core
        path = self.status_path or os.path.join(core.local_data_dir(), "Leonida", "run-status.json")
        found = core.read_status(path)
        published = self.ctx.bus.last("status")
        if isinstance(published, dict) and isinstance(published.get("phases"), dict):
            if found is None or (_number(published.get("updated_unix_ms")) or 0) > (_number(found.get("updated_unix_ms")) or 0):
                found = published
        return found

    def take(self) -> dict:
        """Measures once and returns the sample (also kept and published by run())."""
        now = time.time()
        sample: dict = {"t": round(now, 3)}
        why: dict = {"cpu_temp_c": WHY_CPU_TEMP}
        times = cpu_times()
        total, cores = cpu_percent(self._cpu_before, times)
        self._cpu_before = times
        known = [c for c in cores if c is not None]
        sample["cpu_percent"] = total
        sample["cpu_busiest"] = max(known) if known else None
        sample["cpu_cores"] = cores
        if total is None:
            why["cpu_percent"] = WHY_NOT_WINDOWS if not common.WINDOWS else Msg('first measurement: load shows from the second second')
        sample["cpu_temp_c"] = None
        memory = common.memory_status()
        if memory:
            sample["ram_total_mb"] = memory["ram_total_mb"]
            sample["ram_used_mb"] = memory["ram_total_mb"] - memory["ram_free_mb"]
            sample["commit_limit_mb"] = memory["commit_limit_mb"]
            sample["commit_used_mb"] = memory["commit_limit_mb"] - memory["commit_free_mb"]
        else:
            for key in ("ram_total_mb", "ram_used_mb", "commit_limit_mb", "commit_used_mb"):
                sample[key] = None
            why["ram"] = WHY_NOT_WINDOWS
        reading, gpu_why = self.gpu_reading()
        for key in GPU_KEYS:
            value = reading.get(key) if reading else None
            if key in ("vram_used_mb", "vram_total_mb", "gpu_temp_c", "gpu_clock_mhz") and value is not None:
                value = int(round(value))
            sample[key] = value
            if value is None:
                why[key] = gpu_why or WHY_NA
        sample["gpu_why"] = gpu_why
        try:
            game = game_numbers(self.read_status(), now * 1000)
        except Exception:   # a status file of a newer runtime must not stop the sampler; no traceback: once a
            # second it would fill the console, and the page says only that the file did not read
            game, why["game"] = None, Msg("the game's status file could not be read")
        sample["game"] = game
        if game is None:
            why.setdefault("game", WHY_NO_GAME)
        sample["why"] = why
        return sample

    def keep(self, sample: dict) -> None:
        """Keeps the sample (without its live-only parts) and makes it the latest."""
        stored = {key: value for key, value in sample.items() if key not in ("cpu_cores", "why", "gpu_why")}
        if isinstance(stored.get("game"), dict):
            stored["game"] = {k: v for k, v in stored["game"].items() if k not in ("run", "long_by_cause")}
        with self.lock:
            self.samples.append(stored)
            self.latest = sample

    def history(self, seconds: float) -> list[dict]:
        with self.lock:
            samples = list(self.samples)
        return window(samples, seconds, time.time() + 0.001)

    # ---- the thread

    def run(self) -> None:
        next_at = time.monotonic()
        while not self.stopping.is_set():
            try:
                self._watch_child()
                sample = self.take()
                self.keep(sample)
                self.ctx.bus.publish("sample", sample)
            except Exception:   # one bad second must not end the sampling
                import traceback
                traceback.print_exc()
            next_at += INTERVAL
            delay = next_at - time.monotonic()
            if delay < 0:       # the PC slept or the thread was held up: start counting again from now
                next_at, delay = time.monotonic(), 0.0
            self.stopping.wait(delay)

    def start(self) -> None:
        self.thread = threading.Thread(target=self.run, name="cognac-hardware-sampler", daemon=True)
        self.thread.start()

    def stop(self) -> None:
        self.stopping.set()
        self._stop_child()
        if self.thread is not None and self.thread is not threading.current_thread():
            self.thread.join(timeout=3)
        self._stop_child()      # a child the loop started while it was being stopped


# ---------------------------------------------------------------- the module's state

_lock = threading.RLock()
_sampler: Sampler | None = None
_facts: dict = {"facts": None, "error": None, "busy": False, "at": 0.0}
_facts_ready = threading.Condition(_lock)
_facts_thread: threading.Thread | None = None
# The facts thread's own events (a new pair each start, so that a thread still ending from an earlier start never
# goes on with the new one's).
_refresh = threading.Event()
_facts_stop = threading.Event()
_process_cache: dict = {"at": 0.0, "rows": [], "source": "none"}


def _may_spawn(ctx) -> bool:
    """nvidia-smi and PowerShell are looked up and started, except in a test (an isolated settings folder with
    nothing to be run), where nothing at all is started."""
    return not (getattr(ctx, "isolated", False) and not getattr(ctx, "can_run", True))


def _read_facts_fast(ctx) -> dict:
    spawn = _may_spawn(ctx)
    return build_facts(Registry(), memory=common.memory_status(), topology=cpu_topology(),
                       smi=read_smi_facts(smi_path()) if spawn else None, displays=display_adapters(),
                       drives=fixed_drives(), nvidia_driver=getattr(ctx.core, "nvidia_driver", None))


def _read_facts(ctx, slow_allowed: bool) -> tuple[dict | None, str | None]:
    """(facts, error): the fast path; the core's PowerShell reading when that fails and `slow_allowed`."""
    error = None
    if common.WINDOWS:
        try:
            found = _read_facts_fast(ctx)
            if facts_usable(found):
                return found, None
            error = Msg('the registry and Windows counters did not answer')
        except Exception as err:   # an odd registry or ctypes failure: the PowerShell reading is the fallback
            error = f"{type(err).__name__}: {err}"
    else:
        error = WHY_NOT_WINDOWS
    if slow_allowed and common.WINDOWS and _may_spawn(ctx):
        found = ctx.core.read_facts()
        if facts_usable(found):
            found = dict(found)
            found.update(source="powershell", read_at=time.time())
            return found, None
        error = (error or "") + Msg('; PowerShell (Get-CimInstance) did not answer either')
    return None, error


def _store_facts(found: dict | None, error: str | None) -> None:
    with _facts_ready:
        if found is not None:
            _facts["facts"] = found
            _facts["at"] = time.time()
        _facts["error"] = error
        _facts["busy"] = False
        _facts_ready.notify_all()
    sampler = _sampler
    if sampler is not None and found and isinstance(found.get("nvidia"), dict):
        sampler._gpu_main = found["nvidia"].get("index")


def _facts_loop(ctx, stopping: threading.Event, refresh: threading.Event) -> None:
    while not stopping.is_set():
        with _lock:
            _facts["busy"] = True
        try:
            found, error = _read_facts(ctx, slow_allowed=True)
        except Exception as err:   # never let the thread die: the page shows the error instead
            found, error = None, f"{type(err).__name__}: {err}"
        if stopping.is_set():
            with _facts_ready:
                _facts["busy"] = False
                _facts_ready.notify_all()
            return
        _store_facts(found, error)
        if _may_spawn(ctx) and not stopping.is_set():
            try:   # what the card and drives can do: once at the start and with every reading of the facts
                refresh_capabilities(ctx)
            except Exception as err:   # the probe's own failure is shown on the Hardware page
                with _lock:
                    _caps.update(error=f"{type(err).__name__}: {err}", busy=False)
        if found is not None:
            try:
                ctx.changed("hardware")
            except Exception:   # the bus of a launcher that is closing: nobody is left to tell
                pass
        refresh.wait(FACTS_EVERY)
        refresh.clear()


def facts(ctx) -> dict | None:
    """What this PC has (cached; the shape of core.read_facts, with extras); None while it is not known. Never runs
    PowerShell on the caller's thread: the fast path only, when nothing is cached yet."""
    fixture = _fixture(ctx)
    if fixture is not None:     # a made-up PC (preview and tests): this PC is not read
        return fixture.get("facts") or {}
    with _lock:
        cached = _facts["facts"]
        busy = _facts["busy"]
    if cached is not None:
        return cached
    if busy:
        with _facts_ready:
            _facts_ready.wait_for(lambda: not _facts["busy"], timeout=1.5)
            if _facts["facts"] is not None:
                return _facts["facts"]
    found, error = _read_facts(ctx, slow_allowed=False)
    if found is not None:
        _store_facts(found, None)
    return found


def latest() -> dict | None:
    """The last once-a-second sample; None before the first."""
    sampler = _sampler
    if sampler is None:
        return None
    with sampler.lock:
        return sampler.latest


def _processes(fresh: bool = False) -> tuple[list[dict], str, float]:
    with _lock:
        if not fresh and time.time() - _process_cache["at"] < PROCESSES_REUSE:
            return _process_cache["rows"], _process_cache["source"], _process_cache["at"]
    rows, source = process_rows()
    at = time.time()
    with _lock:
        _process_cache.update(at=at, rows=rows, source=source)
    return rows, source, at


def _console_of(ctx, asked: str | None) -> str:
    """The console a warning is about: the one asked for, else the Graphics page's current one, else Series S."""
    if asked:
        if asked.casefold() not in CONSOLES:
            raise ApiError(Msg('Parameter "console": series-s or series-x.'))
        return asked.casefold()
    config = ctx.module("config")
    if config is not None and hasattr(config, "describe"):
        try:
            return normal_console(config.describe(ctx).get("console"))
        except Exception:   # Graphics not written yet or its options not set: Series S, the default profile
            return "series-s"
    return "series-s"


def warnings(ctx, console: str = "series-s") -> list[str]:
    """What stands in the way of a start on this PC, as Russian lines: core.facts_warnings on fresh memory, drive and
    card numbers; a page file that Windows grows while commit is short; and, when memory is short, the programs
    that hold the most (informational: the launcher closes nothing)."""
    console = normal_console(console)
    reading = None
    sampler = _sampler
    if sampler is not None:
        reading, _why = sampler.gpu_reading()
    rows, _source, _at = _processes()
    try:
        settings = ctx.settings()
    except Exception:   # a broken launcher.json: the drive of the default data folder is checked
        settings = {}
    return warnings_for(ctx.core, facts(ctx), settings, console, common.memory_status(), fixed_drives(),
                        reading.get("vram_used_mb") if reading else None, group_programs(rows, os.getpid()))


def _play_build(ctx) -> bool | None:
    """Whether d3d12\\target\\play\\leonida.exe is there (what the RTX-optimized profile starts)."""
    repo = getattr(ctx, "repo", None)
    if not repo:
        return None
    return os.path.isfile(os.path.join(repo, "d3d12", "target", "play", "leonida.exe"))


def recommend(ctx) -> str:
    """The profile id for this PC (recommend_for on the facts and the probe's capabilities)."""
    return recommend_for(facts(ctx), capabilities(ctx), _play_build(ctx))[0]


def _recommendation(found: dict | None, ctx=None) -> dict | None:
    if not found:
        return None
    caps = capabilities(ctx) if ctx is not None else None
    profile, why = recommend_for(found, caps, _play_build(ctx) if ctx is not None else None)
    return {"profile": profile, "name": PROFILE_NAMES.get(profile, profile), "reason": why,
            "tier": PROFILE_TIERS.get(profile, profile)}


# ---------------------------------------------------------------- the capability probe (gpu_probe.py)

_caps: dict = {"raw": None, "error": None, "busy": False, "at": 0.0, "source": None, "native": None}
PROBE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "gpu_probe.py")
PROBE_VERSION = 1                       # what a probe's answer says of itself (gpu_probe.py PROBE_VERSION)
# The native window (launcher\native\host: CognacLauncher.exe) gives its own path to its backend in this variable;
# `CognacLauncher.exe --probe` prints the same JSON as gpu_probe.py, from C++, in a process of its own.
NATIVE_HOST_ENV = "COGNAC_NATIVE_HOST"
NATIVE_HOST_NAME = "CognacLauncher.exe"
_native_host = ""                       # its value, once `start` took it out of the environment


def remember_capabilities(raw: dict | None, error: str | None = None) -> None:
    """Keeps a probe's answer (the probe thread does it; a test hands in made-up ones)."""
    with _lock:
        _caps.update(raw=raw if isinstance(raw, dict) else None, error=error, busy=False, at=time.time())


def native_probe_command(environ=None) -> list[str] | None:
    """[<CognacLauncher.exe>, "--probe"] when the native window named itself (COGNAC_NATIVE_HOST) and that path is an
    existing file of that very name; None otherwise (the launcher was started as a script, or the variable names
    something else: nothing but the launcher's own program is ever run from it)."""
    named = environ.get(NATIVE_HOST_ENV) if environ is not None else os.environ.get(NATIVE_HOST_ENV) or _native_host
    path = str(named or "").strip().strip('"')
    if not path or os.path.basename(path).casefold() != NATIVE_HOST_NAME.casefold() or not os.path.isfile(path):
        return None
    return [path, "--probe"]


def probe_answer(code: int | None, out: str, version: int | None = None) -> tuple[dict | None, str | None]:
    """(the JSON object a probe printed, None) or (None, why not): no answer in time, an exit code, not JSON, not an
    object, or (with `version`) another probe version than this launcher reads."""
    if code is None:
        return None, tr('the probe did not answer within {0:.0f} s', (PROBE_TIMEOUT_S))
    if code != 0:
        return None, tr('the probe exited with code {0}', (code))
    try:
        import json
        data = json.loads(out)
    except ValueError:
        return None, Msg('the probe did not answer with JSON')
    if not isinstance(data, dict):
        return None, Msg('the probe did not answer with an object')
    if version is not None and data.get("probe_version") != version:
        return None, tr('the probe answered as version {0}, and version {1} is read', (data.get("probe_version")), (version))
    return data, None


def run_probe(ctx) -> tuple[dict | None, str | None]:
    """(raw answer, error) of one probe of this PC in a process of its own (time limit PROBE_TIMEOUT_S, no window):
    the native window's `CognacLauncher.exe --probe` first, when it named itself and the launcher may run things;
    when that fails, does not answer in time or does not print a JSON object of the probe version read here,
    gpu_probe.py exactly as ever. Which of the two answered, and why the native one did not, is kept for the
    diagnostics (state.hardware.probe). Never for a made-up PC, and never in a test's preview (nothing is started
    there); in any preview (--no-run) the native program is not run."""
    if _fixture(ctx) is not None:
        return None, Msg('a made-up PC is shown: this PC is not probed')
    if not common.WINDOWS:
        return None, WHY_NOT_WINDOWS
    if not _may_spawn(ctx):
        return None, Msg("the probe is not run in the launcher's test mode")
    native_why = None
    command = native_probe_command() if getattr(ctx, "can_run", True) else None
    if command is not None:
        data, native_why = probe_answer(*common.quiet_run(command, timeout=PROBE_TIMEOUT_S), version=PROBE_VERSION)
        if data is not None:
            with _lock:
                _caps.update(source="native", native=None)
            return data, None
    data, error = probe_answer(*common.quiet_run([sys.executable, "-I", PROBE], timeout=PROBE_TIMEOUT_S))
    with _lock:
        _caps.update(source="python" if data is not None else _caps.get("source"),
                     native=str(native_why) if native_why else None)
    return data, error


def refresh_capabilities(ctx) -> dict | None:
    with _lock:
        _caps["busy"] = True
    raw, error = run_probe(ctx)
    if raw is None:
        with _lock:
            _caps.update(error=error, busy=False)
    else:
        remember_capabilities(raw)
    return capabilities(ctx)


def capabilities(ctx) -> dict | None:
    """What the probe read (summarize_capabilities' shape, with this PC's facts); None before the first answer.
    Cheap: no process is started here."""
    fixture = _fixture(ctx) if ctx is not None else None
    with _lock:
        raw = fixture["raw"] if fixture is not None else _caps["raw"]
    if raw is None:
        return None
    with _lock:
        known = (fixture.get("facts") or {}) if fixture is not None else _facts["facts"]
    caps = summarize_capabilities(raw, known, selected=_choice(ctx).get("adapter") if ctx is not None else None)
    if caps is not None and ctx is not None:
        repo = getattr(ctx, "repo", None)
        agility = bool(repo) and any(os.path.isfile(os.path.join(repo, "d3d12", "target", build, "D3D12",
                                                                 "D3D12Core.dll")) for build in ("play", "diag"))
        if agility:
            caps["requirements"] = requirements(caps, agility=True)
    return caps


def _caps_answer(ctx) -> dict:
    caps = capabilities(ctx)
    with _lock:
        error, busy, at = _caps["error"], _caps["busy"], _caps["at"]
    found = facts(ctx)
    play = _play_build(ctx)
    # Only from what the probe read: without it the card is a name in the registry, and a profile picked from that
    # alone (explain_for's "no card" rule) would be the lightest even for an RTX 3060.
    explained = explain_for(found, caps, play_build=play) if caps else None
    threads = (found or {}).get("threads")
    workers = {"count": safe_workers(threads, found), "threads": threads,
               "commit_free_gb": (found or {}).get("commit_free_gb"),
               "rule": Msg('logical processors − 2, at most 14, and at most (free committable memory − 3 GB) / 1 GB: a shader build process takes up to 0.9 GB (Shader Center, shaders.py Governor)')}
    # The two profiles measured on the RTX 3060 12 GB are named only to that card (or when they are the choice):
    # no other card is shown a profile of another card's name.
    own = _reference_card((caps or {}).get("gpu")) or (explained or {}).get("profile") in REFERENCE_PROFILES
    tiers = {key: value for key, value in PROFILE_TIERS.items() if own or key not in REFERENCE_PROFILES}
    names = {key: value for key, value in PROFILE_NAMES.items() if own or key not in REFERENCE_PROFILES}
    with _lock:
        probe = {"source": "fixture" if _fixture(ctx) is not None else _caps.get("source"),
                 "native_error": _caps.get("native")}
    return {"capabilities": caps, "error": None if caps else (error or Msg('capabilities not read yet')),
            "reading": busy, "read_at": at or None, "explain": explained, "play_build": play,
            "tiers": tiers, "names": names, "workers": workers, "probe": probe}


def optimize(ctx, apply: bool) -> dict:
    """Auto Detect & Optimize: the explanation, and with `apply` the profile chosen through the Graphics module
    (the same as its own profile button; the diagnostics stay as they are)."""
    answer = _caps_answer(ctx)
    explained = answer["explain"]
    if explained is None:
        raise ApiError(Msg('Information about this PC has not been collected yet: wait a few seconds.'), status=409)
    result = {"explain": explained, "applied": False}
    if apply:
        if explained["blockers"]:
            raise ApiError(Msg("This PC does not meet the runtime's requirements: ") + " ".join(explained["blockers"]), status=409)
        config = ctx.module("config")
        if config is None:
            raise ApiError(Msg('The "Graphics" section did not load: there is nothing to choose a profile from.'), status=503)
        state = config.choose_profile(ctx, explained["profile"])
        cap = explained["suggest"].get("fps_cap")
        variants = (getattr(config, "PROFILES_BY_ID", {}).get(explained["profile"]) or {}).get("variants") or {}
        if cap is not None and cap in (variants.get("fps_cap") or []) and hasattr(config, "set_option"):
            try:
                state = config.set_option(ctx, "fps_cap", cap)
            except ApiError:
                pass        # a profile without that cap among its own: the profile's cap stays
        result.update(applied=True, profile=state.get("profile"), profile_name=state.get("profile_name"))
    return result


# ---------------------------------------------------------------- this PC as one account (backend/machine.py)

def _choice(ctx) -> dict:
    """{adapter, display}: what the player chose on "Подбор настроек" (<settings>\\tuning.json); {} without one."""
    read = getattr(ctx, "read_json", None)
    if not callable(read):
        return {}
    try:
        found = read(PC_FILE, {})
    except Exception:   # a settings folder that cannot be read: no choice
        return {}
    return {key: found.get(key) for key in ("adapter", "display") if isinstance(found.get(key), str)}


def _fixture(ctx) -> dict | None:
    """The made-up PC the launcher was started with (`--hardware-fixture`, preview and tests only), or None."""
    found = getattr(ctx, "hardware_fixture", None)
    return found if isinstance(found, dict) and isinstance(found.get("raw"), dict) else None


def _runtime_view(ctx) -> dict:
    """What the active runtime has, as backend/runtimes.py says it (cognac_info); {"active": False} without one."""
    module = ctx.module("runtimes") if hasattr(ctx, "module") else None
    info = getattr(module, "cognac_info", None)
    if not callable(info):
        return {"active": False}
    try:
        return info(ctx) or {"active": False}
    except Exception:   # another module's mistake must not hide this PC
        traceback.print_exc()
        return {"active": False}


_log_cache: dict = {}        # {key: (path, mtime, size), log}: the newest log is read once per state of its file


def _last_log(runtime: dict) -> tuple[dict | None, str | None, float | None]:
    """(parsed header, path, time) of the newest log of the active Cognac runtime; (None, None, None) without one."""
    root = runtime.get("root")
    if not root:
        return None, None, None
    newest = None
    for rel in (("logs", "play.log"), ("logs", "city-v2-validation", "play.log")):
        path = os.path.join(root, *rel)
        try:
            when = os.path.getmtime(path)
        except OSError:
            continue
        if newest is None or when > newest[1]:
            newest = (path, when)
    if newest is None:
        return None, None, None
    try:
        key = (newest[0], newest[1], os.path.getsize(newest[0]))
    except OSError:
        return None, None, None
    with _lock:
        if _log_cache.get("key") == key:
            return _log_cache["log"], newest[0], newest[1]
    found = machine.parse_log(machine.read_log_head(newest[0]))
    with _lock:
        _log_cache.update(key=key, log=found)
    return found, newest[0], newest[1]


def adapter(ctx) -> dict | None:
    """The adapter the pages calculate for (the player's choice, else machine.default_adapter), as backend/machine.py
    describes it; None when no adapter is known. Cheap: what is cached, no log and no runtime looked at."""
    fixture = _fixture(ctx)
    if fixture is not None:
        raw, known = fixture["raw"], fixture.get("facts") or {}
    else:
        with _lock:
            raw, known = _caps["raw"], _facts["facts"]
    cards = machine.hardware_adapters(machine.adapters_of(raw, known))
    return machine.find_adapter(cards, _choice(ctx).get("adapter")) or machine.default_adapter(cards)


def pc(ctx, refresh: bool = False, target: str | None = None) -> dict:
    """This PC as one account (backend/machine.py build): what every page shows and the one recommendation. With
    `refresh` the facts and the probe are read again first ("Обновить данные"); `target` is the output the
    recommendation is made for (1080p, 1440p, 4k; the selected monitor's without one)."""
    fixture = _fixture(ctx)
    if fixture is not None:
        raw, known, error, at = fixture["raw"], fixture.get("facts") or {}, None, fixture["raw"].get("read_at")
    else:
        if refresh:
            found, error = _read_facts(ctx, slow_allowed=False)
            if found is not None:
                _store_facts(found, None)
            if _may_spawn(ctx):
                refresh_capabilities(ctx)
        known = facts(ctx) or {}
        with _lock:
            raw, error, at = _caps["raw"], _caps["error"], _caps["at"]
    choice = _choice(ctx)
    runtime = _runtime_view(ctx)
    log, log_path, log_when = _last_log(runtime)
    game = ctx.game_dir() if hasattr(ctx, "game_dir") else ""
    cache = runtime.get("cache") or (ctx.data_root() if hasattr(ctx, "data_root") else "")
    drives = {"game": machine.drive_of(game, common.disk_usage), "cache": machine.drive_of(cache, common.disk_usage)}
    return machine.build(raw, known, selected=choice.get("adapter"), display=choice.get("display"), runtime=runtime,
                         log=log, log_path=log_path, log_when=log_when, drives=drives, target=target,
                         fixture={key: fixture[key] for key in ("name", "title", "note") if key in fixture}
                         if fixture else None,
                         error=None if raw else (str(error) if error else None), read_at=at or None)


def select_pc(ctx, body: dict) -> dict:
    """Remembers which adapter (by its id) and which monitor the pages calculate for; "" or null = by itself again."""
    now = pc(ctx)
    change = {}
    if "adapter" in body:
        wanted = common.arg_str(body, "adapter", "", max_len=80)
        if wanted and machine.find_adapter(now["adapters"], wanted) is None:
            raise ApiError(Msg('This PC has no such display adapter: refresh the data and choose again.'), status=404)
        change["adapter"] = wanted or None
    if "display" in body:
        wanted = common.arg_str(body, "display", "", max_len=80)
        if wanted and not any(d.get("device") == wanted for d in now["displays"]):
            raise ApiError(Msg('This PC has no such monitor: refresh the data and choose again.'), status=404)
        change["display"] = wanted or None
    ctx.update_json(PC_FILE, {}, lambda data: data.update(change))
    ctx.changed("hardware")
    return pc(ctx)


SENSORS = (("cpu_percent", Msg('CPU load', 1), Msg('NtQuerySystemInformation, once a second')),
           ("cpu_temp_c", Msg('CPU temperature'), ""),
           ("ram", Msg('RAM and committable memory'), Msg('GlobalMemoryStatusEx, once a second')),
           ("gpu_percent", Msg('GPU load'), Msg('nvidia-smi, once a second')),
           ("vram_used_mb", Msg('Video memory'), Msg('nvidia-smi, once a second')),
           ("gpu_temp_c", Msg('GPU temperature'), "nvidia-smi"),
           ("gpu_power_w", Msg('GPU power'), "nvidia-smi"),
           ("gpu_fan_percent", Msg('GPU fan'), "nvidia-smi"),
           ("gpu_clock_mhz", Msg('GPU clock'), "nvidia-smi"),
           ("game", Msg('Game metrics'), Msg('run-status.json, which the game writes once a second')))


def sensors(sample: dict | None) -> list[dict]:
    """Each sensor with where it comes from, or why it has no number now."""
    why = (sample or {}).get("why") or {}
    rows = []
    for key, name, source in SENSORS:
        if sample is None:
            reason = WHY_CPU_TEMP if key == "cpu_temp_c" else Msg('data collection has not started yet')
        else:
            reason = why.get(key)
        rows.append({"id": key, "name": name, "ok": reason is None, "source": source, "why": reason})
    return rows


# ---------------------------------------------------------------- routes, state, threads

def routes(ctx) -> dict:
    """(METHOD, "/api/hardware/<action>") -> handler(query: dict) -> dict."""

    def get_facts(query: dict) -> dict:
        if common.arg_bool(query, "refresh", False):
            if _facts_thread is not None and _facts_thread.is_alive():
                with _facts_ready:
                    _facts["busy"] = True
                _refresh.set()
                with _facts_ready:     # the fast path takes well under a second; PowerShell is left to its thread
                    _facts_ready.wait_for(lambda: not _facts["busy"], timeout=4.0)
            elif _fixture(ctx) is None:
                found, error = _read_facts(ctx, slow_allowed=False)
                _store_facts(found, error)
        found = facts(ctx)
        with _lock:
            error, busy, at = _facts["error"], _facts["busy"], _facts["at"]
        return {"facts": found, "error": None if found else (error or Msg('information is still being collected')),
                "refreshing": busy, "read_at": at or None, "recommended": _recommendation(found, ctx),
                "sensors": sensors(latest())}

    def get_capabilities(query: dict) -> dict:
        return _caps_answer(ctx)

    def post_refresh_capabilities(_body: dict) -> dict:
        def work(progress):
            progress(None, None, Msg('Querying DXGI, Direct3D 12, NVML, drives and displays…'))
            refresh_capabilities(ctx)
            ctx.changed("hardware")
            answer = _caps_answer(ctx)
            return {"ok": answer["capabilities"] is not None, "error": answer["error"]}
        return {"job": ctx.jobs.start("hardware-probe", work, title=Msg('PC capability check'), quiet=True)}

    def post_optimize(body: dict) -> dict:
        return optimize(ctx, common.arg_bool(body, "apply", False))

    def get_pc(query: dict) -> dict:
        return pc(ctx, refresh=common.arg_bool(query, "refresh", False),
                  target=common.arg_str(query, "target", "", max_len=12) or None)

    def post_select_pc(body: dict) -> dict:
        return select_pc(ctx, body)

    def get_history(query: dict) -> dict:
        seconds = common.arg_int(query, "seconds", 300, lo=1, hi=HISTORY)
        sampler = _sampler
        samples = sampler.history(seconds) if sampler is not None else []
        last = latest()
        return {"seconds": seconds, "interval": INTERVAL, "samples": samples, "latest": last,
                "sampling": sampler is not None, "sensors": sensors(last)}

    def get_processes(query: dict) -> dict:
        limit = common.arg_int(query, "limit", 12, lo=1, hi=60)
        everything = common.arg_bool(query, "all", False)
        console = _console_of(ctx, common.arg_str(query, "console", "", max_len=20) or None)
        rows, source, at = _processes(fresh=common.arg_bool(query, "fresh", False))
        programs = group_programs(rows, os.getpid())
        shown = [p for p in programs if everything or p["kind"] != "system"]
        hidden = [p for p in programs if p["kind"] == "system"]
        game_runs = any(p["kind"] == "game" for p in programs)
        memory = common.memory_status()
        return {"programs": shown[:limit], "count": len(shown), "source": source, "read_at": at,
                "system_hidden": 0 if everything else len(hidden),
                "system_private_mb": round(sum(p["private_mb"] or 0 for p in hidden), 1),
                "memory": memory, "console": console, "game_runs": game_runs,
                "need": {"commit_gb": NEED_COMMIT_GB[console], "ram_gb": NEED_RAM_GB[console]},
                "advice": memory_advice(memory, console, game_runs)}

    def get_warnings(query: dict) -> dict:
        console = _console_of(ctx, common.arg_str(query, "console", "", max_len=20) or None)
        return {"console": console, "console_name": CONSOLE_NAMES[console], "warnings": warnings(ctx, console),
                "memory": common.memory_status(),
                "need": {"commit_gb": NEED_COMMIT_GB[console], "ram_gb": NEED_RAM_GB[console]}}

    def get_latest(_query: dict) -> dict:
        return {"sample": latest()}

    lab=common.load_by_path("cognac_presentmon",os.path.join(os.path.dirname(__file__),"presentmon.py"))
    return {("GET", "/api/hardware/presentmon"):lambda q:lab.history(ctx),
            ("POST", "/api/hardware/presentmon/export"):lambda body:lab.export_json(ctx,body),
            ("POST", "/api/hardware/presentmon"):lambda body:lab.import_csv(ctx,body),
            ("GET", "/api/hardware/facts"): get_facts,
            ("GET", "/api/hardware/history"): get_history,
            ("GET", "/api/hardware/processes"): get_processes,
            ("GET", "/api/hardware/warnings"): get_warnings,
            ("GET", "/api/hardware/latest"): get_latest,
            ("GET", "/api/hardware/capabilities"): get_capabilities,
            ("POST", "/api/hardware/capabilities/refresh"): post_refresh_capabilities,
            ("POST", "/api/hardware/optimize"): post_optimize,
            ("GET", "/api/hardware/pc"): get_pc,
            ("POST", "/api/hardware/pc/select"): post_select_pc}


def state(ctx) -> dict:
    """This module's part of GET /api/state: cached things only."""
    with _lock:
        found, error, busy = _facts["facts"], _facts["error"], _facts["busy"]
    fixture = _fixture(ctx)
    if fixture is not None:
        found, error, busy = fixture.get("facts") or {}, None, False
    last = latest()
    with _lock:
        caps_ready, caps_error = _caps["raw"] is not None or fixture is not None, _caps["error"]
        probe = {"source": "fixture" if fixture is not None else _caps.get("source"), "native_error": _caps.get("native")}
    return {"ready": found is not None, "facts": found, "facts_error": None if found else error,
            "facts_reading": busy, "latest": last, "sampling": _sampler is not None, "history_seconds": HISTORY,
            "recommended": _recommendation(found, ctx), "sensors": sensors(last),
            "capabilities_ready": caps_ready, "capabilities_error": None if caps_ready else caps_error,
            # Which probe answered: "native" (CognacLauncher.exe --probe), "python" (gpu_probe.py), "fixture" (a
            # made-up PC), None (none yet); and why the native one was not taken when it was tried.
            "probe": probe}


def start(ctx) -> None:
    """Starts the sampler (and its nvidia-smi child) and the thread that reads the facts."""
    global _sampler, _facts_thread, _facts_stop, _refresh, _native_host
    stop(ctx)
    # Read once and taken out: what the launcher starts inherits the environment, and a runtime counts every COGNAC_
    # variable it does not know as a setting (its list of pipelines to prepare would be another one).
    _native_host = os.environ.pop(NATIVE_HOST_ENV, _native_host)
    _facts_stop, _refresh = threading.Event(), threading.Event()
    sampler = Sampler(ctx, spawn=_may_spawn(ctx))
    with _lock:
        _sampler = sampler
        cached = _facts["facts"]
    if cached and isinstance(cached.get("nvidia"), dict):
        sampler._gpu_main = cached["nvidia"].get("index")
    sampler.start()
    fixture = _fixture(ctx)
    if fixture is not None:
        # A made-up PC (preview and tests): its facts and its probe answer stand for this PC's, which is not read.
        _store_facts(dict(fixture.get("facts") or {}), None)
        remember_capabilities(fixture["raw"])
        return
    _facts_thread = threading.Thread(target=_facts_loop, args=(ctx, _facts_stop, _refresh),
                                     name="cognac-hardware-facts", daemon=True)
    _facts_thread.start()


def stop(ctx) -> None:
    """Stops the sampler, ends nvidia-smi, and lets the facts thread end."""
    global _sampler, _facts_thread
    with _lock:
        sampler, _sampler = _sampler, None
    _facts_stop.set()
    _refresh.set()
    if sampler is not None:
        sampler.stop()
    thread, _facts_thread = _facts_thread, None
    if thread is not None and thread is not threading.current_thread():
        thread.join(timeout=1)
