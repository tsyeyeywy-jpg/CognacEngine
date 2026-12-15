#!/usr/bin/env python3
"""Tests of the COGNAC launcher's hardware backend (launcher/cognac/backend/hardware.py; owner: MONITOR).

Standard library only; runs with `python -I tests/test_cognac_hardware.py`. Nothing here starts a program: the
module is given a test context (an isolated settings folder with nothing to be run), in which it starts neither
nvidia-smi nor PowerShell, and every parser is fed made-up text and numbers.
"""
from __future__ import annotations

import importlib.util
import io
import json
import os
import shutil
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
BACKEND = os.path.join(REPO, "launcher", "cognac", "backend")


def load(name: str, path: str):
    module = sys.modules.get(name)
    if module is not None and os.path.normcase(getattr(module, "__file__", "") or "") == os.path.normcase(path):
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = load("cognac_common", os.path.join(BACKEND, "common.py"))
hardware = load("cognac_hardware", os.path.join(BACKEND, "hardware.py"))
core = common.load_core()


class FakeContext:
    """What hardware.py uses of a common.Context, with nothing to be run and no settings of the user's."""

    isolated = True
    can_run = False

    def __init__(self, settings: dict | None = None):
        self.core = core
        self.bus = common.EventBus()
        self._settings = settings or {}
        self.changes = []

    def settings(self) -> dict:
        return dict(self._settings)

    def module(self, _name: str):
        return None

    def changed(self, module=None) -> None:
        self.changes.append(module)


class FakeRegistry:
    """HKLM as a dict: {path: {"values": {...}, "subkeys": [...]}}."""

    def __init__(self, keys: dict):
        self.keys = keys

    def values(self, path: str, names: tuple) -> dict:
        found = self.keys.get(path, {}).get("values", {})
        return {name: found[name] for name in names if name in found}

    def subkeys(self, path: str) -> list:
        return list(self.keys.get(path, {}).get("subkeys", []))


GIB = 1024 ** 3


def this_pc_registry(paging=("?:\\pagefile.sys",), existing=("\\??\\C:\\pagefile.sys",)) -> FakeRegistry:
    gpu = hardware.GPU_CLASS
    return FakeRegistry({
        hardware.CPU_KEY: {"values": {"ProcessorNameString": "AMD Ryzen 7 5700X 8-Core Processor             ",
                                      "~MHz": 3400}},
        hardware.MEMORY_KEY: {"values": {"PagingFiles": list(paging), "ExistingPageFiles": list(existing)}},
        gpu: {"subkeys": ["0000", "0001", "0002", "Configuration", "Properties"]},
        gpu + "\\0000": {"values": {"DriverDesc": "NVIDIA GeForce RTX 3060", "DriverVersion": "32.0.16.1088",
                                    "HardwareInformation.qwMemorySize": 12 * GIB,
                                    "HardwareInformation.MemorySize": 4293918720}},
        # A card taken out long ago: its key stays in the class, EnumDisplayDevices no longer names it.
        gpu + "\\0001": {"values": {"DriverDesc": "NVIDIA GeForce GTX 970", "DriverVersion": "31.0.15.3623",
                                    "HardwareInformation.MemorySize": (4 * GIB - 1).to_bytes(4, "little")}},
        gpu + "\\0002": {"values": {"DriverVersion": "1.0"}},       # no name: not a card to show
        hardware.OS_KEY: {"values": {"ProductName": "Windows 10 Home", "DisplayVersion": "25H2",
                                     "CurrentBuild": "26200"}},
    })


MEMORY = {"ram_total_mb": 32654, "ram_free_mb": 18205, "commit_limit_mb": 53850, "commit_free_mb": 29214}


def live_status(now_ms: float, **changes) -> dict:
    """A run-status.json of a run in its scene (the shape status.rs writes; the numbers are made up)."""
    status = {
        "version": 1, "pid": 40448, "updated_unix_ms": now_ms - 400, "uptime_ms": 412000, "phase": "scene",
        "phases": {"start": 0, "first_frame": 1561, "scene": 66368}, "exit_code": None, "ended": None,
        "frames": 9000, "last_frame_age_ms": 30,
        "now": {"fps": 21.6, "frame_ms": 46.2, "draws": 3337, "scene": True, "submitting_thread_ms": 32.6,
                "card_wait_ms": 0.0, "card_busy_percent": 86},
        "all": {"frames": 9500, "fps_average": 30.1},
        "scene": {"frames": 7000, "seconds": 330.0, "fps_average": 21.4, "fps_median": 23.2, "fps_1_percent_low": 7.5,
                  "fps_least": 0.2, "frame_ms_median": 43.0, "frame_ms_99th": 130.0, "frame_ms_longest": 4400.0,
                  "frames_of_250_ms_or_more": 12, "frames_over_1_s": 2},
        "long_frames": {"by_cause": {"pipelines": 5, "memory": 1, "submitting_thread": 4, "card": 0, "title": 2},
                        "last": []},
        "pipelines": {"queued": 3, "made": 470, "loaded": 400, "waited_ms": 100},
        "memory": {"commit_left_mb": 3100, "physical_free_mb": 9000, "card_used_mb": 9318, "card_budget_mb": 11161},
        "process": {"cores_busy": 2.4, "read_mb_a_second": 1.8},
    }
    status.update(changes)
    return status


# ---------------------------------------------------------------- nvidia-smi

class SmiLines(unittest.TestCase):
    def test_a_good_line(self):
        reading = hardware.parse_smi_line("0, 86, 9318, 12288, 71, 151.35, 64, 1852\r\n")
        self.assertEqual(reading, {"index": 0, "gpu_percent": 86.0, "vram_used_mb": 9318.0, "vram_total_mb": 12288.0,
                                   "gpu_temp_c": 71.0, "gpu_power_w": 151.35, "gpu_fan_percent": 64.0,
                                   "gpu_clock_mhz": 1852.0})

    def test_values_the_card_does_not_give_are_none(self):
        reading = hardware.parse_smi_line("1, 12, 600, 8192, 40, [N/A], [N/A], 210")
        self.assertEqual(reading["index"], 1)
        self.assertIsNone(reading["gpu_power_w"])
        self.assertIsNone(reading["gpu_fan_percent"])
        self.assertEqual(reading["gpu_clock_mhz"], 210.0)
        reading = hardware.parse_smi_line("0, [Not Supported], 600, 8192, N/A, 20.1, 0, [Unknown Error]")
        self.assertIsNone(reading["gpu_percent"])
        self.assertIsNone(reading["gpu_temp_c"])
        self.assertIsNone(reading["gpu_clock_mhz"])
        self.assertEqual(reading["gpu_fan_percent"], 0.0, "a fan that stands still is a real 0, not a missing value")

    def test_garbage_is_not_a_reading(self):
        for line in ("", "No devices were found", "NVIDIA-SMI has failed because it couldn't communicate",
                     "index, utilization.gpu [%], memory.used [MiB], memory.total [MiB], temperature.gpu, "
                     "power.draw [W], fan.speed [%], clocks.current.graphics [MHz]",
                     "0, 86, 9318, 12288, 71, 151.35, 64",              # a field short
                     "0, 86, 9318, 12288, 71, 151.35, 64, 1852, 7",     # a field over
                     "0, 86 %, 9318, 12288, 71, 151.35, 64, 1852",      # units: not what nounits gives
                     "0, nan, 9318, 12288, 71, 151.35, 64, 1852", "0, inf, 1, 1, 1, 1, 1, 1",
                     "-1, 86, 9318, 12288, 71, 151.35, 64, 1852", "0.5, 86, 9318, 12288, 71, 151.35, 64, 1852",
                     "[N/A], 86, 9318, 12288, 71, 151.35, 64, 1852", None, 42):
            self.assertIsNone(hardware.parse_smi_line(line), repr(line))

    def test_the_facts_query(self):
        cards = hardware.parse_smi_facts("0, NVIDIA GeForce RTX 3060, 610.88, 12288\r\n"
                                         "garbage\n1, NVIDIA RTX A2000, 610.88, [N/A]\n")
        self.assertEqual(cards, [{"index": 0, "name": "NVIDIA GeForce RTX 3060", "driver": "610.88", "memory_mb": 12288},
                                 {"index": 1, "name": "NVIDIA RTX A2000", "driver": "610.88", "memory_mb": None}])
        self.assertEqual(hardware.parse_smi_facts(""), [])
        self.assertEqual(hardware.parse_smi_facts("No devices were found"), [])

    def test_the_child_asks_for_the_fields_its_parser_reads(self):
        self.assertEqual(len(hardware.SMI_FIELDS), len(hardware.SMI_KEYS))
        self.assertEqual(hardware.SMI_FIELDS[0], "index")
        for field in ("utilization.gpu", "memory.used", "memory.total", "temperature.gpu", "power.draw", "fan.speed",
                      "clocks.current.graphics"):
            self.assertIn(field, hardware.SMI_FIELDS)


# ---------------------------------------------------------------- the processor

class CpuArithmetic(unittest.TestCase):
    def test_load_of_each_processor_and_in_all(self):
        before = [(1000, 3000, 500), (2000, 4000, 100)]
        # core 0: 100 ticks spent (60 kernel with 50 idle in it, 40 user): 50 busy -> 50 %
        # core 1: 100 ticks spent (100 kernel, all of them idle): 0 %
        after = [(1050, 3060, 540), (2100, 4100, 100)]
        total, cores = hardware.cpu_percent(before, after)
        self.assertEqual(cores, [50.0, 0.0])
        self.assertEqual(total, 25.0)

    def test_a_processor_fully_busy(self):
        total, cores = hardware.cpu_percent([(0, 0, 0)], [(0, 70, 30)])
        self.assertEqual((total, cores), (100.0, [100.0]))

    def test_counters_that_did_not_move_or_went_back(self):
        total, cores = hardware.cpu_percent([(5, 10, 10), (5, 10, 10)], [(5, 10, 10), (4, 30, 10)])
        self.assertEqual(cores, [None, None])
        self.assertIsNone(total)
        total, cores = hardware.cpu_percent([(5, 10, 10), (0, 0, 0)], [(5, 10, 10), (10, 20, 0)])
        self.assertEqual(cores, [None, 50.0])
        self.assertEqual(total, 50.0, "a processor whose counters stood still does not count in the total")

    def test_idle_over_the_time_spent_is_clamped(self):
        _total, cores = hardware.cpu_percent([(0, 0, 0)], [(150, 100, 0)])
        self.assertEqual(cores, [0.0])

    def test_no_first_reading_or_another_count(self):
        self.assertEqual(hardware.cpu_percent(None, [(1, 2, 3)]), (None, []))
        self.assertEqual(hardware.cpu_percent([(1, 2, 3)], None), (None, []))
        self.assertEqual(hardware.cpu_percent([(1, 2, 3)], [(1, 2, 3), (4, 5, 6)]), (None, []))

    @unittest.skipUnless(common.WINDOWS, "NtQuerySystemInformation is Windows'")
    def test_the_real_counters_have_a_reading_a_processor(self):
        times = hardware.cpu_times()
        self.assertEqual(len(times), os.cpu_count())
        for idle, kernel, user in times:
            self.assertLessEqual(idle, kernel, "kernel time includes idle time")
            self.assertGreaterEqual(user, 0)


# ---------------------------------------------------------------- the ring of samples

class Ring(unittest.TestCase):
    def test_bounds_and_what_is_kept(self):
        sampler = hardware.Sampler(FakeContext(), spawn=False)
        now = time.time()
        for i in range(hardware.HISTORY + 100):
            sampler.keep({"t": now - (hardware.HISTORY + 100) + i + 1, "cpu_percent": float(i), "cpu_cores": [1.0],
                          "why": {"cpu_temp_c": "x"}, "gpu_why": None,
                          "game": {"fps": 20.0, "run": {"frames": 1}, "long_by_cause": {"card": 1}}})
        self.assertEqual(len(sampler.samples), hardware.HISTORY)
        self.assertEqual(sampler.samples[0]["cpu_percent"], 100.0, "the oldest hundred went")
        stored = sampler.samples[-1]
        self.assertNotIn("cpu_cores", stored)
        self.assertNotIn("why", stored)
        self.assertEqual(stored["game"], {"fps": 20.0}, "the run's summary stays with the latest sample only")
        self.assertIn("cpu_cores", sampler.latest)
        self.assertIn("run", sampler.latest["game"])
        self.assertEqual(len(sampler.history(60)), 60)
        self.assertEqual(len(sampler.history(hardware.HISTORY)), hardware.HISTORY)
        self.assertEqual(len(sampler.history(10 ** 6)), hardware.HISTORY)

    def test_window(self):
        samples = [{"t": 100.0 + i} for i in range(10)]
        self.assertEqual([s["t"] for s in hardware.window(samples, 3, 109.5)], [107.0, 108.0, 109.0])
        self.assertEqual(hardware.window(samples, 3, 500.0), [])
        self.assertEqual(hardware.window([], 3, 1.0), [])


# ---------------------------------------------------------------- the facts

class Facts(unittest.TestCase):
    def facts(self, **kwargs) -> dict:
        options = {"memory": MEMORY, "topology": (8, 16),
                   "smi": [{"index": 0, "name": "NVIDIA GeForce RTX 3060", "driver": "610.88", "memory_mb": 12288}],
                   "displays": {"nvidia geforce rtx 3060"},
                   "drives": [{"drive": "C:", "free_gb": 20.5, "gb": 222.7}, {"drive": "D:", "free_gb": 31.4, "gb": 814.3}],
                   "page_size": lambda path: int(20.7 * GIB) if path.upper() == "C:\\PAGEFILE.SYS" else None,
                   "nvidia_driver": core.nvidia_driver, "now": 1796181488.0}
        options.update(kwargs.pop("options", {}))
        return hardware.build_facts(kwargs.pop("reg", this_pc_registry()), **options)

    def test_the_shape_of_the_cores_facts(self):
        facts = self.facts()
        for key in ("cpu", "cores", "threads", "ram_gb", "ram_free_gb", "commit_limit_gb", "commit_free_gb",
                    "page_auto", "page_files", "gpus", "vram_gb", "vram_used_gb", "drives"):
            self.assertIn(key, facts)
        self.assertEqual(facts["cpu"], "AMD Ryzen 7 5700X 8-Core Processor")
        self.assertEqual((facts["cores"], facts["threads"], facts["cpu_mhz"]), (8, 16, 3400))
        self.assertAlmostEqual(facts["ram_gb"], 31.89, places=2)
        self.assertAlmostEqual(facts["commit_free_gb"], 28.53, places=2)
        self.assertTrue(facts["page_auto"])
        self.assertEqual(facts["page_files"], [{"path": "C:\\pagefile.sys", "drive": "C:", "gb": 20.7, "grows": True,
                                                "min_gb": None, "max_gb": None}])
        self.assertEqual(facts["vram_gb"], 12.0)
        self.assertEqual(facts["os"], {"name": "Windows 11 Home", "version": "25H2", "build": "26200"})
        self.assertEqual(facts["read_at"], 1796181488.0)
        json.dumps(facts)   # JSON all through (registry bytes included)
        # The core's own functions read it as they read what its PowerShell command prints.
        self.assertEqual(core.main_card(facts)["name"], "NVIDIA GeForce RTX 3060")
        self.assertTrue(core.is_stable_card(facts))
        self.assertIn("RTX 3060", core.facts_text(facts))
        self.assertIn("610.88", core.facts_text(facts))

    def test_cards_present_and_nvidia_smi(self):
        facts = self.facts()
        self.assertEqual([card["name"] for card in facts["gpus"]], ["NVIDIA GeForce RTX 3060"],
                         "the card taken out and the key without a name are left out")
        card = facts["gpus"][0]
        self.assertEqual((card["driver"], card["driver_nvidia"], card["vram_gb"]), ("32.0.16.1088", "610.88", 12.0))
        self.assertEqual(facts["nvidia"], {"index": 0, "name": "NVIDIA GeForce RTX 3060", "driver": "610.88",
                                           "memory_mb": 12288})

    def test_without_nvidia_smi_or_a_list_of_adapters(self):
        facts = self.facts(options={"smi": None, "displays": None})
        names = [card["name"] for card in facts["gpus"]]
        self.assertEqual(names, ["NVIDIA GeForce RTX 3060", "NVIDIA GeForce GTX 970"])
        self.assertEqual(facts["gpus"][0]["driver_nvidia"], "610.88", "NVIDIA's number from Windows' driver version")
        self.assertAlmostEqual(facts["gpus"][1]["vram_gb"], 4.0, places=2)   # REG_BINARY MemorySize
        self.assertIsNone(facts["nvidia"])

    def test_adapter_names_that_match_nothing_keep_the_registry(self):
        facts = self.facts(options={"displays": {"some remote display adapter"}, "smi": None})
        self.assertEqual(len(facts["gpus"]), 2)

    def test_a_fixed_page_file_and_no_memory(self):
        reg = this_pc_registry(paging=("C:\\pagefile.sys 16384 16384", "D:\\pagefile.sys 0 0"),
                               existing=("\\??\\C:\\pagefile.sys", "\\??\\D:\\pagefile.sys"))
        facts = self.facts(reg=reg, options={"memory": None, "topology": None})
        self.assertFalse(facts["page_auto"])
        self.assertEqual(facts["page_mode"], "system")
        c_drive, d_drive = facts["page_files"]
        self.assertEqual((c_drive["grows"], c_drive["min_gb"], c_drive["max_gb"]), (False, 16.0, 16.0))
        self.assertEqual((d_drive["grows"], d_drive["gb"]), (True, None))
        self.assertIsNone(facts["ram_gb"])
        self.assertIsNone(facts["cores"])
        self.assertEqual(facts["threads"], os.cpu_count())
        self.assertFalse(hardware.facts_usable(facts), "no RAM known: the PowerShell reading is tried instead")
        self.assertTrue(hardware.facts_usable(self.facts()))

    def test_paging_files(self):
        self.assertEqual(hardware.parse_paging_files(["?:\\pagefile.sys"]), ("auto", []))
        self.assertEqual(hardware.parse_paging_files([]), ("none", []))
        self.assertEqual(hardware.parse_paging_files(None), ("none", []))
        self.assertEqual(hardware.parse_paging_files([""]), ("none", []))
        mode, files = hardware.parse_paging_files("C:\\pagefile.sys")
        self.assertEqual((mode, files[0]["grows"], files[0]["kind"]), ("system", True, "system"))
        mode, files = hardware.parse_paging_files(["C:\\pagefile.sys 16384 16384"])
        self.assertEqual((mode, files[0]["grows"], files[0]["min_mb"]), ("fixed", False, 16384))
        mode, files = hardware.parse_paging_files(["c:\\pagefile.sys 16384 16384", "D:\\pagefile.sys 4096 32768"])
        self.assertEqual((mode, [f["grows"] for f in files], files[0]["drive"]), ("custom", [False, True], "C:"))


# ---------------------------------------------------------------- warnings

class Warnings(unittest.TestCase):
    programs = [{"name": "msedge.exe", "count": 34, "private_mb": 3300.0, "ws_mb": 2900.0, "kind": "program"},
                {"name": "svchost.exe", "count": 84, "private_mb": 3071.8, "ws_mb": 2104.8, "kind": "system"},
                {"name": "leonida.exe", "count": 1, "private_mb": 19000.0, "ws_mb": 19000.0, "kind": "game"},
                {"name": "Telegram.exe", "count": 1, "private_mb": 788.0, "ws_mb": 587.0, "kind": "program"},
                {"name": "tiny.exe", "count": 1, "private_mb": 20.0, "ws_mb": 30.0, "kind": "program"}]

    def base(self, paging=("?:\\pagefile.sys",)) -> dict:
        return hardware.build_facts(this_pc_registry(paging=paging), memory=MEMORY, topology=(8, 16),
                                    displays={"nvidia geforce rtx 3060"}, drives=[], page_size=lambda _p: 13 * GIB)

    def test_short_of_commit_with_a_page_file_windows_grows(self):
        memory = {"ram_total_mb": 32654, "ram_free_mb": 10240, "commit_limit_mb": 46000, "commit_free_mb": 20685}
        lines = hardware.warnings_for(core, self.base(), {}, "series-s", memory, [], None, self.programs)
        text = "\n".join(lines)
        # The core's "commit" is said in the launcher's words (launcher_words).
        self.assertIn('Little free committable memory (RAM + page file)', text)
        self.assertNotIn("free commit ", text)
        self.assertIn("20.2 GB", text)
        self.assertTrue(any(line.startswith("The page file is managed by Windows") and "hitches" in line
                            and "the launcher does not change it" in line for line in lines))
        programs = [line for line in lines if line.startswith('What can be closed')]
        self.assertEqual(len(programs), 1)
        self.assertIn("msedge.exe (34 processes) 3.2 GB", programs[0])
        self.assertIn("Telegram.exe 0.8 GB", programs[0])
        for left_out in ("svchost", "leonida", "tiny"):
            self.assertNotIn(left_out, programs[0])
        self.assertIn("closes nothing", programs[0])

    def test_enough_memory_says_nothing(self):
        memory = {"ram_total_mb": 65536, "ram_free_mb": 40000, "commit_limit_mb": 80000, "commit_free_mb": 60000}
        drives = [{"drive": "C:", "free_gb": 100.0, "gb": 500.0}, {"drive": "D:", "free_gb": 300.0, "gb": 1000.0}]
        self.assertEqual(hardware.warnings_for(core, self.base(), {}, "series-s", memory, drives, 1200.0,
                                               self.programs), [])

    def test_a_fixed_page_file_has_no_growth_line(self):
        memory = {"ram_total_mb": 32654, "ram_free_mb": 20000, "commit_limit_mb": 46000, "commit_free_mb": 20000}
        lines = hardware.warnings_for(core, self.base(paging=("C:\\pagefile.sys 16384 16384",)), {}, "series-s",
                                      memory, [], None, self.programs)
        self.assertFalse(any(line.startswith("The page file is managed") for line in lines))
        self.assertTrue(any("Little free committable memory" in line for line in lines))

    def test_series_x_needs_more(self):
        memory = {"ram_total_mb": 32654, "ram_free_mb": 25000, "commit_limit_mb": 53850, "commit_free_mb": 30000}
        self.assertFalse(any("committable memory" in line for line in hardware.warnings_for(
            core, self.base(), {}, "series-s", memory, [], None, self.programs)))
        lines = hardware.warnings_for(core, self.base(), {}, "series-x", memory, [], None, self.programs)
        self.assertTrue(any("about 34 GB" in line for line in lines))

    def test_card_memory_and_drives_from_fresh_numbers(self):
        memory = {"ram_total_mb": 65536, "ram_free_mb": 40000, "commit_limit_mb": 80000, "commit_free_mb": 60000}
        drives = [{"drive": "C:", "free_gb": 3.0, "gb": 222.0}]
        lines = hardware.warnings_for(core, self.base(), {"data_dir": "C:\\Leonida"}, "series-s", memory, drives,
                                      7000.0, [])
        text = "\n".join(lines)
        self.assertIn("video memory", text)
        self.assertIn("Drive C:", text)

    def test_no_facts_yet_still_checks_memory(self):
        memory = {"ram_total_mb": 16384, "ram_free_mb": 4000, "commit_limit_mb": 20000, "commit_free_mb": 9000}
        lines = hardware.warnings_for(core, None, {}, "series-s", memory, None, None, [])
        self.assertTrue(any("Little free committable memory" in line for line in lines))
        self.assertTrue(any("Only 3.9 GB of RAM free" in line for line in lines))
        self.assertEqual(hardware.warnings_for(core, None, {}, "series-s", None, None, None, []), [])

    def test_the_advice_under_the_table(self):
        short = hardware.memory_advice({"ram_total_mb": 32654, "ram_free_mb": 12000, "commit_limit_mb": 46000,
                                        "commit_free_mb": 20480}, "series-s", False)
        self.assertIn("about 27 GB of free committable memory (RAM plus page file) and 17 GB of free RAM", short)
        self.assertNotIn("free commit ", short)
        self.assertIn("about 7.0 GB short", short)
        self.assertIn("closes nothing", short)
        enough = hardware.memory_advice(MEMORY, "series-s", False)
        self.assertIn("that is enough", enough)
        # 16.98 GB free is shown as 17,0 and compared as such: never "не хватает около 0,0 ГБ".
        edge = hardware.memory_advice({"ram_total_mb": 32654, "ram_free_mb": 17387, "commit_limit_mb": 53850,
                                       "commit_free_mb": 32000}, "series-s", False)
        self.assertIn("that is enough", edge)
        self.assertNotIn("0.0 GB short", edge)
        running = hardware.memory_advice(MEMORY, "series-x", True)
        self.assertIn("Series X", running)
        self.assertIn("running game", running)


# ---------------------------------------------------------------- processes

class Processes(unittest.TestCase):
    def test_tasklist_in_two_languages(self):
        text = ('"System Idle Process","0","Services","0","8 K"\r\n'
                '"msedge.exe","1234","Console","1","123,456 K"\r\n'
                '"Telegram.exe","4321","Console","1","602 112 КБ"\r\n'
                'INFO: something else\r\n')
        rows = hardware.parse_tasklist_csv(text)
        self.assertEqual([(r["name"], r["pid"]) for r in rows], [("System Idle Process", 0), ("msedge.exe", 1234),
                                                                  ("Telegram.exe", 4321)])
        self.assertAlmostEqual(rows[1]["ws_mb"], 120.6, places=1)
        self.assertAlmostEqual(rows[2]["ws_mb"], 588.0, places=1)
        self.assertIsNone(rows[1]["private_mb"])
        self.assertEqual(hardware.parse_tasklist_csv(""), [])

    def test_grouped_by_program(self):
        rows = [{"name": "msedge.exe", "pid": 1, "private_mb": 100.0, "ws_mb": 150.0},
                {"name": "MSEDGE.EXE", "pid": 2, "private_mb": 50.5, "ws_mb": 10.0},
                {"name": "svchost.exe", "pid": 3, "private_mb": 900.0, "ws_mb": 900.0},
                {"name": "leonida.exe", "pid": 4, "private_mb": 19000.0, "ws_mb": 18000.0},
                {"name": "python.exe", "pid": 5, "private_mb": 5000.0, "ws_mb": 5000.0},
                {"name": "", "pid": 0, "private_mb": 0.0, "ws_mb": 0.0},
                {"name": "notes.exe", "pid": 6, "private_mb": None, "ws_mb": 70.0}]
        groups = hardware.group_programs(rows, skip_pid=5)
        self.assertEqual([g["name"] for g in groups], ["leonida.exe", "svchost.exe", "msedge.exe", "notes.exe"])
        self.assertEqual([g["kind"] for g in groups], ["game", "system", "program", "program"])
        edge = groups[2]
        self.assertEqual((edge["count"], edge["private_mb"], edge["ws_mb"]), (2, 150.5, 160.0))
        self.assertIsNone(groups[3]["private_mb"])

    @unittest.skipUnless(common.WINDOWS, "NtQuerySystemInformation is Windows'")
    def test_the_real_list_has_this_process(self):
        rows, source = hardware.process_rows()
        self.assertEqual(source, "ntquery")
        mine = [r for r in rows if r["pid"] == os.getpid()]
        self.assertEqual(len(mine), 1)
        self.assertTrue(mine[0]["name"].lower().startswith("python"))
        self.assertGreater(mine[0]["ws_mb"], 1)


# ---------------------------------------------------------------- the game's own numbers

class GameNumbers(unittest.TestCase):
    now = 1796181488000.0

    def test_a_run_in_its_scene(self):
        game = hardware.game_numbers(live_status(self.now), self.now)
        self.assertTrue(game["scene"])
        self.assertEqual((game["fps"], game["frame_ms"], game["thread_ms"]), (21.6, 46.2, 32.6))
        self.assertEqual((game["card_busy_percent"], game["draws"], game["queued"]), (86.0, 3337, 3))
        self.assertEqual((game["card_used_mb"], game["card_budget_mb"], game["commit_left_mb"]), (9318.0, 11161.0, 3100.0))
        self.assertIsNone(game["menu_fps"])
        self.assertEqual(game["run"]["fps_1_percent_low"], 7.5)
        self.assertIsNone(game["run"]["fps_01_percent_low"], "an older runtime does not write it")
        self.assertEqual(game["long_by_cause"]["pipelines"], 5)
        json.dumps(game)

    def test_logos_and_menus_are_not_the_games_frame_rate(self):
        status = live_status(self.now)
        status["now"] = dict(status["now"], scene=False, fps=60.0, frame_ms=16.6)
        game = hardware.game_numbers(status, self.now)
        self.assertFalse(game["scene"])
        self.assertIsNone(game["fps"])
        self.assertIsNone(game["frame_ms"])
        self.assertIsNone(game["thread_ms"])
        self.assertEqual(game["menu_fps"], 60.0)

    def test_before_the_first_frame(self):
        status = live_status(self.now, phases={"start": 0, "title_started": 524}, last_frame_age_ms=-1)
        status["now"] = {"fps": 0.0, "frame_ms": 0.0, "draws": 0, "scene": False, "card_busy_percent": -1}
        game = hardware.game_numbers(status, self.now)
        self.assertFalse(game["first_frame"])
        self.assertIsNone(game["fps"])
        self.assertIsNone(game["menu_fps"])
        self.assertIsNone(game["card_busy_percent"])

    def test_a_frame_that_does_not_come_is_zero_frames_a_second(self):
        game = hardware.game_numbers(live_status(self.now, last_frame_age_ms=5800), self.now)
        self.assertEqual((game["fps"], game["frame_ms"], game["stalled_ms"]), (0.0, 5800.0, 5800.0))

    def test_unknown_numbers_are_none(self):
        status = live_status(self.now)
        status["now"] = dict(status["now"], card_busy_percent=-1)
        status["memory"] = {"card_used_mb": 0, "card_budget_mb": 0}
        del status["pipelines"]
        game = hardware.game_numbers(status, self.now)
        self.assertIsNone(game["card_busy_percent"])
        self.assertIsNone(game["card_used_mb"])
        self.assertIsNone(game["card_budget_mb"])
        self.assertIsNone(game["queued"])
        self.assertIsNone(game["commit_left_mb"])

    def test_not_a_live_run(self):
        self.assertIsNone(hardware.game_numbers(None, self.now))
        self.assertIsNone(hardware.game_numbers({"version": 1}, self.now))
        self.assertIsNone(hardware.game_numbers(live_status(self.now - 6000), self.now), "not rewritten for 6 s")
        self.assertIsNone(hardware.game_numbers(live_status(self.now, ended="window closed"), self.now))
        self.assertIsNone(hardware.game_numbers(live_status(self.now, exit_code=0), self.now))


# ---------------------------------------------------------------- the module as the server uses it

class Module(unittest.TestCase):
    def setUp(self):
        self.ctx = FakeContext()
        hardware.start(self.ctx)

    def tearDown(self):
        hardware.stop(self.ctx)

    def wait_for_samples(self, count: int) -> None:
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline and len(hardware._sampler.samples) < count:
            time.sleep(0.05)
        self.assertGreaterEqual(len(hardware._sampler.samples), count)

    def test_sampling_without_starting_anything(self):
        self.wait_for_samples(2)
        sampler = hardware._sampler
        self.assertIsNone(sampler._child, "a test context starts no nvidia-smi")
        sample = hardware.latest()
        self.assertIsNone(sample["gpu_percent"])
        self.assertEqual(sample["why"]["gpu_percent"], hardware.WHY_TEST)
        self.assertIsNone(sample["cpu_temp_c"])
        self.assertEqual(sample["why"]["cpu_temp_c"], 'Windows has no standard CPU temperature sensor')
        if common.WINDOWS:
            self.assertIsNotNone(sample["cpu_percent"])
            self.assertEqual(len(sample["cpu_cores"]), os.cpu_count())
            self.assertGreater(sample["ram_used_mb"], 0)
            self.assertGreater(sample["commit_limit_mb"], sample["ram_total_mb"] * 0.5)
        json.dumps(hardware.state(self.ctx))
        self.assertTrue(hardware.state(self.ctx)["sampling"])

    def test_history_query_limits(self):
        get = hardware.routes(self.ctx)[("GET", "/api/hardware/history")]
        self.wait_for_samples(2)
        answer = get({})
        self.assertEqual(answer["seconds"], 300)
        self.assertGreaterEqual(len(answer["samples"]), 2)
        self.assertEqual(get({"seconds": "900"})["seconds"], 900)
        self.assertEqual(len(get({"seconds": "1"})["samples"]), 1)
        for bad in ("0", "901", "-5", "abc", "1.5", "99999999999999999999"):
            with self.assertRaises(common.ApiError, msg=bad) as caught:
                get({"seconds": bad})
            self.assertEqual(caught.exception.status, 400)
        self.assertEqual({row["id"] for row in answer["sensors"]},
                         {key for key, _name, _source in hardware.SENSORS})

    def test_warnings_and_processes_routes(self):
        routes = hardware.routes(self.ctx)
        answer = routes[("GET", "/api/hardware/warnings")]({"console": "series-x"})
        self.assertEqual(answer["console"], "series-x")
        self.assertEqual(answer["need"], {"commit_gb": 34.0, "ram_gb": 22.0})
        self.assertIsInstance(answer["warnings"], list)
        self.assertEqual(routes[("GET", "/api/hardware/warnings")]({})["console"], "series-s")
        with self.assertRaises(common.ApiError):
            routes[("GET", "/api/hardware/warnings")]({"console": "playstation"})
        listed = routes[("GET", "/api/hardware/processes")]({"limit": "3"})
        self.assertLessEqual(len(listed["programs"]), 3)
        self.assertTrue(all(p["kind"] != "system" for p in listed["programs"]))
        self.assertIn("closes nothing", listed["advice"])
        with self.assertRaises(common.ApiError):
            routes[("GET", "/api/hardware/processes")]({"limit": "0"})
        json.dumps(listed)
        self.assertIn("sample", routes[("GET", "/api/hardware/latest")]({}))

    def test_status_file_of_a_live_run(self):
        folder = tempfile.mkdtemp(prefix="cognac-hw-")
        try:
            path = os.path.join(folder, "run-status.json")
            with open(path, "w", encoding="utf-8", newline="\n") as f:
                json.dump(live_status(time.time() * 1000), f)
            sampler = hardware.Sampler(self.ctx, spawn=False, status_path=path)
            sample = sampler.take()
            self.assertEqual(sample["game"]["fps"], 21.6)
            self.assertNotIn("game", sample["why"])
            with open(path, "w", encoding="utf-8", newline="\n") as f:
                json.dump(live_status(time.time() * 1000 - 60000), f)
            sample = sampler.take()
            self.assertIsNone(sample["game"])
            self.assertEqual(sample["why"]["game"], 'Game not running')
            # The runner's newer "status" event wins over an old file.
            self.ctx.bus.publish("status", live_status(time.time() * 1000, now={"fps": 30.0, "frame_ms": 33.3,
                                                                                 "scene": True, "draws": 10}))
            self.assertEqual(sampler.take()["game"]["fps"], 30.0)
        finally:
            shutil.rmtree(folder, ignore_errors=True)

    def test_stop_ends_the_sampler(self):
        self.wait_for_samples(1)
        hardware.stop(self.ctx)
        self.assertIsNone(hardware.latest())
        self.assertFalse(hardware.state(self.ctx)["sampling"])


class Recommendation(unittest.TestCase):
    def test_profiles_by_card(self):
        def facts(name, vram=None):
            return {"gpus": [{"name": name, "driver": "", "vram_gb": vram}], "vram_gb": vram}
        self.assertEqual(hardware.recommend_for(facts("NVIDIA GeForce RTX 3060", 12.0))[0], "rtx3060")
        self.assertEqual(hardware.recommend_for(facts("NVIDIA GeForce RTX 3060"))[0], "rtx3060")
        profile, why = hardware.recommend_for(facts("NVIDIA GeForce RTX 3060", 8.0))
        self.assertEqual(profile, "performance")
        self.assertIn("12 GB", why)
        # No measurement says which set is the lightest: the reason names the profile and what it does.
        self.assertNotIn("light", why.lower())
        self.assertIn('"Performance"', why)
        self.assertEqual([hardware.plural_ru(n, *common.pl("process|processes")) for n in (1, 3, 5, 11, 21, 34)],
                         ["process", "processes", "processes", "processes", "processes", "processes"])
        self.assertEqual(hardware.recommend_for(facts("AMD Radeon RX 6700 XT", 12.0))[0], "performance")
        self.assertEqual(hardware.recommend_for(None)[0], "performance")
        self.assertEqual(hardware.recommend_for({"gpus": [{"name": "Intel(R) UHD Graphics"},
                                                          {"name": "NVIDIA GeForce RTX 3060"}]})[0], "rtx3060")

    def test_sensor_rows(self):
        rows = hardware.sensors(None)
        self.assertTrue(all(not row["ok"] for row in rows))
        rows = {row["id"]: row for row in hardware.sensors({"why": {"cpu_temp_c": hardware.WHY_CPU_TEMP}})}
        self.assertTrue(rows["gpu_percent"]["ok"])
        self.assertFalse(rows["cpu_temp_c"]["ok"])
        self.assertEqual(rows["cpu_temp_c"]["why"], hardware.WHY_CPU_TEMP)


class NativeProbe(unittest.TestCase):
    """`CognacLauncher.exe --probe` first, gpu_probe.py when it fails. The host here is a stand-in program (a few
    lines of Python behind the script launcher this Python comes with), and gpu_probe.py is a stand-in too, so that
    nothing of this PC is asked."""

    @classmethod
    def setUpClass(cls):
        cls.fixtures = load("cognac_fixtures", os.path.join(REPO, "launcher", "cognac", "tools", "fixtures.py"))
        cls.tmp = tempfile.mkdtemp(prefix="cognac-native-probe-")
        cls.host = cls.fixtures.script_program(os.path.join(cls.tmp, "host", "CognacLauncher.exe"), (
            "import json, os, sys, time\n"
            "mode = open(os.path.join(os.path.dirname(os.path.abspath(sys.argv[0])), 'mode.txt')).read().strip()\n"
            "assert sys.argv[1:] == ['--probe'], sys.argv\n"
            "if mode == 'hang':\n    time.sleep(6)\n"
            "if mode == 'exit':\n    sys.exit(1)\n"
            "if mode == 'garbage':\n    print('not json at all')\n    sys.exit(0)\n"
            "if mode == 'list':\n    print('[1, 2]')\n    sys.exit(0)\n"
            "print(json.dumps({'probe_version': 2 if mode == 'version' else 1, 'who': 'native', 'dxgi': {'adapters': []}}))\n"))
        cls.python_probe = os.path.join(cls.tmp, "probe.py")
        with open(cls.python_probe, "w", encoding="utf-8") as f:
            f.write("import json\nprint(json.dumps({'probe_version': 1, 'who': 'python', 'dxgi': {'adapters': []}}))\n")

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def setUp(self):
        if self.host is None:
            self.skipTest("this Python has no script launcher to make a stand-in program of")
        self.kept = (hardware.PROBE, hardware.PROBE_TIMEOUT_S, dict(hardware._caps), os.environ.get(hardware.NATIVE_HOST_ENV))
        hardware.PROBE = self.python_probe
        hardware._caps.update(raw=None, error=None, busy=False, at=0.0, source=None, native=None)
        os.environ[hardware.NATIVE_HOST_ENV] = self.host
        self.ctx = FakeContext()
        self.ctx.isolated, self.ctx.can_run = False, True        # a launcher that may run things

    def tearDown(self):
        hardware.PROBE, hardware.PROBE_TIMEOUT_S = self.kept[0], self.kept[1]
        hardware._caps.clear()
        hardware._caps.update(self.kept[2])
        if self.kept[3] is None:
            os.environ.pop(hardware.NATIVE_HOST_ENV, None)
        else:
            os.environ[hardware.NATIVE_HOST_ENV] = self.kept[3]

    def mode(self, word: str) -> None:
        with open(os.path.join(os.path.dirname(self.host), "mode.txt"), "w", encoding="utf-8") as f:
            f.write(word)

    def test_the_native_program_answers(self):
        self.mode("good")
        self.assertEqual(hardware.native_probe_command(), [self.host, "--probe"])
        data, error = hardware.run_probe(self.ctx)
        self.assertEqual((data["who"], error), ("native", None))
        self.assertEqual(hardware.state(self.ctx)["probe"], {"source": "native", "native_error": None})
        self.assertIsNotNone(hardware.refresh_capabilities(self.ctx))
        self.assertEqual(hardware._caps_answer(self.ctx)["probe"]["source"], "native")

    def test_garbage_an_exit_code_another_version_and_a_hang_fall_back_to_gpu_probe_py(self):
        hardware.PROBE_TIMEOUT_S = 20.0
        for word, said in (("garbage", "JSON"), ("list", "object"), ("exit", "code 1"), ("version", "version 2")):
            with self.subTest(host=word):
                self.mode(word)
                data, error = hardware.run_probe(self.ctx)
                self.assertEqual((data["who"], error), ("python", None))
                probe = hardware.state(self.ctx)["probe"]
                self.assertEqual(probe["source"], "python")
                self.assertIn(said, probe["native_error"])
        self.mode("hang")
        hardware.PROBE_TIMEOUT_S = 1.5
        data, error = hardware.run_probe(self.ctx)
        self.assertEqual((data["who"], error), ("python", None))
        self.assertIn("did not answer within", hardware.state(self.ctx)["probe"]["native_error"])

    def test_only_the_launcher_s_own_program_is_ever_run(self):
        other = os.path.join(os.path.dirname(self.host), "Other.exe")
        shutil.copyfile(self.host, other)
        for value in (other, os.path.join(self.tmp, "nowhere", "CognacLauncher.exe"), "", os.path.dirname(self.host)):
            with self.subTest(value=value):
                self.assertIsNone(hardware.native_probe_command({hardware.NATIVE_HOST_ENV: value}))
        self.assertEqual(hardware.native_probe_command({hardware.NATIVE_HOST_ENV: f'"{self.host}"'}), [self.host, "--probe"])
        os.environ[hardware.NATIVE_HOST_ENV] = other
        self.mode("good")
        data, _error = hardware.run_probe(self.ctx)
        self.assertEqual(data["who"], "python")
        self.assertEqual(hardware.state(self.ctx)["probe"], {"source": "python", "native_error": None})

    def test_what_the_launcher_starts_does_not_inherit_the_variable(self):
        kept = hardware._native_host
        self.ctx.hardware_fixture = self.fixtures.fixture("rtx4060")        # so that `start` reads nothing of this PC
        try:
            hardware.start(self.ctx)
            self.assertNotIn(hardware.NATIVE_HOST_ENV, os.environ)
            self.assertEqual(hardware.native_probe_command(), [self.host, "--probe"])
            hardware.start(self.ctx)        # started again (another settings folder): still known
            self.assertEqual(hardware.native_probe_command(), [self.host, "--probe"])
        finally:
            hardware.stop(self.ctx)
            hardware._native_host = kept

    def test_a_preview_and_a_made_up_pc_run_neither(self):
        self.mode("good")
        self.ctx.can_run = False                    # --no-run with the usual settings: gpu_probe.py as ever, never the host
        self.assertEqual(hardware.run_probe(self.ctx)[0]["who"], "python")
        calls = []
        real = common.quiet_run
        common.quiet_run = lambda *a, **k: calls.append(a) or (0, "{}")
        try:
            self.ctx.isolated = True                # a test's preview: nothing at all is started
            self.assertIsNone(hardware.run_probe(self.ctx)[0])
            self.ctx.isolated, self.ctx.can_run = False, True
            self.ctx.hardware_fixture = self.fixtures.fixture("rtx4060")
            data, error = hardware.run_probe(self.ctx)
            self.assertIsNone(data)
            self.assertIn("made-up PC", str(error))
            self.assertEqual(hardware.state(self.ctx)["probe"]["source"], "fixture")
        finally:
            common.quiet_run = real
        self.assertEqual(calls, [])

    def test_gpu_probe_py_answers_whatever_a_monitor_is_called(self):
        probe = load("cognac_gpu_probe_names", os.path.join(BACKEND, "gpu_probe.py"))
        told = {"probe_version": 1, "displays": [{"name": "Монитор 液晶 27"}]}
        probe.probe = lambda with_d3d12=True: told
        out = io.TextIOWrapper(io.BytesIO(), encoding="cp1251")     # a Russian Windows' pipe: it has no 液晶
        real, sys.stdout = sys.stdout, out
        try:
            self.assertEqual(probe.main([]) if os.name == "nt" else 0, 0)
        finally:
            sys.stdout = real
        if os.name == "nt":
            self.assertEqual(hardware.probe_answer(0, out.buffer.getvalue().decode("utf-8")), (told, None))

    def test_the_probe_version_this_launcher_reads_is_gpu_probe_py_s(self):
        probe = load("cognac_gpu_probe_under_test", os.path.join(BACKEND, "gpu_probe.py"))
        self.assertEqual(hardware.PROBE_VERSION, probe.PROBE_VERSION)


if __name__ == "__main__":
    unittest.main()
