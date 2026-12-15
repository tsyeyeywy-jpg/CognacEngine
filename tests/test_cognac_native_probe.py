#!/usr/bin/env python3
"""The native hardware probe (launcher/native/host/probe.cpp: `CognacLauncher.exe --probe`) against the Python module it
was ported from (launcher/cognac/backend/gpu_probe.py).

    set COGNAC_TEST_NATIVE_HOST=<path>\\CognacLauncher.exe
    python -I tests/test_cognac_native_probe.py

Skipped unless COGNAC_TEST_NATIVE_HOST names a built CognacLauncher.exe that knows --probe. Both probes only read. One
test opens the launcher's window for a moment, with a backend made up in the temp folder: nothing else is started.

Parity: both probes are asked on this PC, one after the other, and their answers compared key by key: the same keys in
the same order, the same types, the same values. Only what LOOSE lists may differ. The same with --no-d3d12, and with an
nvml.dll that is missing, damaged or another library.

Process: the answer comes within the launcher's time limit, with exit code 0, no window and no process of its own, also
while the launcher is open; a probe that hangs, or that nobody listens to, ends by itself.

SelfTest: --probe-selftest, the parts that call nothing, on made-up values: what the program checks itself, and its
tables (names, rounding, cards and drives of every kind) worked out again here with the original's own functions.
"""
from __future__ import annotations

import collections
import ctypes
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from ctypes import wintypes
from unittest import mock

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
GPU_PROBE = os.path.join(REPO, "launcher", "cognac", "backend", "gpu_probe.py")
HOST = os.environ.get("COGNAC_TEST_NATIVE_HOST", "")
LIMIT_S = 25.0              # backend/hardware.py: PROBE_TIMEOUT_S
TIMED_OUT = 258             # probe.cpp: kTimedOut
STARTED = time.time()


def why_not() -> str | None:
    """Why these tests cannot run here; None when they can."""
    if sys.platform != "win32":
        return "the native launcher is a Windows program"
    if not os.path.isfile(HOST):
        return "set COGNAC_TEST_NATIVE_HOST to a built CognacLauncher.exe"
    with open(HOST, "rb") as file:
        if "--probe-selftest".encode("utf-16-le") not in file.read():       # it would open a window instead
            return "COGNAC_TEST_NATIVE_HOST names a CognacLauncher.exe from before --probe: build it again"
    return None


WHY_NOT = why_not()


# What moves between two calls on one PC, and what is asked of it instead of being equal (besides its type). Nothing else
# in the answer moves: it has no free memory, no battery percentage, no elapsed time and no clock of the moment
# (memory_clock_max_mhz is the highest the card has).
LOOSE = {
    # Each probe's own moment, within the run of this file.
    "read_at": lambda value, _answer: STARTED <= value <= time.time(),
    # Other programs write to the drive in between.
    "drives[].free_gb": lambda value, drive: 0 <= value <= drive["total_gb"],
}


def differences(python: object, native: object, path: str = "", around: object = None) -> list[str]:
    """Where two answers part, a line for each place. Types count (1 is neither 1.0 nor true), and so does the order of
    the keys."""
    if type(python) is not type(native):
        return [f"{path}: {python!r} from Python, {native!r} from C++"]
    plausible = LOOSE.get(re.sub(r"\[\d+\]", "[]", path))
    if plausible is not None and native is not None:
        return [] if plausible(native, around) else [f"{path}: {native!r} from C++ cannot be"]
    if isinstance(python, dict):
        if list(python) != list(native):
            return [f"{path}: the keys {list(python)} from Python, {list(native)} from C++"]
        return [line for key in python
                for line in differences(python[key], native[key], f"{path}.{key}" if path else key, native)]
    if isinstance(python, list):
        if len(python) != len(native):
            return [f"{path}: {len(python)} items from Python, {len(native)} from C++"]
        return [line for i, pair in enumerate(zip(python, native)) for line in differences(*pair, f"{path}[{i}]", native)]
    return [] if python == native else [f"{path}: {python!r} from Python, {native!r} from C++"]


def ask(command: list, env: dict | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, timeout=LIMIT_S, env=env,
                          creationflags=subprocess.CREATE_NO_WINDOW)


def ask_python(*options: str, env: dict | None = None) -> subprocess.CompletedProcess:
    # -X utf8: else Python prints in this PC's code page, which has no room for every adapter's name.
    return ask([sys.executable, "-X", "utf8", "-I", GPU_PROBE, *options], env)


def ask_native(*options: str, env: dict | None = None) -> subprocess.CompletedProcess:
    return ask([HOST, "--probe", *options], env)


def windows_of(pid: int) -> list[tuple[str, int]]:
    """(class, handle) of each visible window of a process."""
    user32 = ctypes.WinDLL("user32")
    prototype = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user32.EnumWindows.argtypes = [prototype, wintypes.LPARAM]
    user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    user32.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    user32.IsWindowVisible.argtypes = [wintypes.HWND]
    found = []

    def each(window, _param):
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(window, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(window):
            name = ctypes.create_unicode_buffer(64)
            user32.GetClassNameW(window, name, 64)
            found.append((name.value, window))
        return True

    user32.EnumWindows(prototype(each), 0)
    return found


class ProcessEntry(ctypes.Structure):
    _fields_ = [("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD), ("th32ProcessID", wintypes.DWORD),
                ("th32DefaultHeapID", ctypes.c_size_t), ("th32ModuleID", wintypes.DWORD), ("cntThreads", wintypes.DWORD),
                ("th32ParentProcessID", wintypes.DWORD), ("pcPriClassBase", wintypes.LONG), ("dwFlags", wintypes.DWORD),
                ("szExeFile", wintypes.WCHAR * 260)]


def children_of(pid: int) -> list[str]:
    """The programs a process has started and that still run."""
    kernel32 = ctypes.WinDLL("kernel32")
    kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    for call in (kernel32.Process32FirstW, kernel32.Process32NextW):
        call.argtypes = [wintypes.HANDLE, ctypes.POINTER(ProcessEntry)]
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    snapshot = kernel32.CreateToolhelp32Snapshot(0x2, 0)        # TH32CS_SNAPPROCESS
    found = []
    entry = ProcessEntry(dwSize=ctypes.sizeof(ProcessEntry))
    more = kernel32.Process32FirstW(snapshot, ctypes.byref(entry))
    while more:
        if entry.th32ParentProcessID == pid:
            found.append(entry.szExeFile)
        more = kernel32.Process32NextW(snapshot, ctypes.byref(entry))
    kernel32.CloseHandle(snapshot)
    return found


def temp_folder(test: unittest.TestCase, name: str = "") -> str:
    folder = tempfile.mkdtemp(prefix="cognac-native-probe-", suffix=name)
    test.addCleanup(shutil.rmtree, folder, ignore_errors=True)
    return folder


class ProbeTest(unittest.TestCase):
    maxDiff = None

    def answer(self, done: subprocess.CompletedProcess) -> dict:
        """The object a probe printed, with a clean end; the text is the one Python's json would write for it."""
        self.assertEqual((done.returncode, done.stderr), (0, b""))
        text = done.stdout.decode("utf-8")
        data = json.loads(text)
        self.assertIsInstance(data, dict)
        self.assertEqual(json.dumps(data, ensure_ascii=False), text)
        return data

    def assert_same(self, python: dict, native: dict) -> None:
        self.assertEqual(differences(python, native), [])


@unittest.skipIf(WHY_NOT, WHY_NOT)
class Parity(ProbeTest):
    def test_the_whole_answer(self):
        python, native = self.answer(ask_python()), self.answer(ask_native())
        self.assert_same(python, native)
        self.assertEqual(native["probe_version"], 1)
        self.assertEqual(native["errors"], {})

    def test_without_direct3d12(self):
        python, native = self.answer(ask_python("--no-d3d12")), self.answer(ask_native("--no-d3d12"))
        self.assert_same(python, native)
        self.assertFalse([adapter for adapter in native["dxgi"]["adapters"] if "d3d12" in adapter])

    def test_an_nvml_that_does_not_work(self):
        """NVML is looked for below the folders two variables name: here folders without it, with a damaged one, and with
        a library that is not NVML. The rest of the answer is there all the same."""
        folder = temp_folder(self)
        place = os.path.join(folder, "System32", "nvml.dll")
        os.mkdir(os.path.dirname(place))
        env = dict(os.environ, SYSTEMROOT=folder, PROGRAMFILES=folder)
        another = os.path.join(os.environ["SYSTEMROOT"], "System32", "version.dll")
        for content, said in ((None, "nvml.dll not found (no NVIDIA driver)"),
                              (b"MZ and nothing behind it", "nvml.dll not found (no NVIDIA driver)"),
                              (another, "nvmlInit failed")):
            with self.subTest(content=content):
                if isinstance(content, bytes):
                    with open(place, "wb") as file:
                        file.write(content)
                elif content:
                    shutil.copyfile(content, place)
                python = self.answer(ask_python("--no-d3d12", env=env))
                native = self.answer(ask_native("--no-d3d12", env=env))
                self.assert_same(python, native)
                self.assertEqual(native["nvml"], {"error": said, "devices": []})
                self.assertEqual(native["errors"], {})


@unittest.skipIf(WHY_NOT, WHY_NOT)
class Process(ProbeTest):
    def test_no_window_and_no_process_of_its_own(self):
        windows, children, looks = [], [], 0
        with subprocess.Popen([HOST, "--probe"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE) as process:
            while process.poll() is None:           # the answer fits into the pipe: it ends without being read
                windows += windows_of(process.pid)
                children += children_of(process.pid)
                looks += 1
                time.sleep(0.005)
            out, err = process.communicate()
        self.answer(subprocess.CompletedProcess(process.args, process.returncode, out, err))
        self.assertGreater(looks, 2)
        self.assertEqual((windows, children), ([], []))

    def test_it_answers_while_the_launcher_is_open(self):
        kernel32 = ctypes.WinDLL("kernel32")
        kernel32.CreateMutexW.restype = wintypes.HANDLE
        kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
        mutex = kernel32.CreateMutexW(None, False, "Local\\CognacLauncher.SingleInstance")
        self.addCleanup(kernel32.CloseHandle, mutex)
        self.assertTrue(mutex)
        self.assertEqual(self.answer(ask_native("--no-d3d12"))["probe_version"], 1)

    def test_the_time_limit(self):
        started = time.monotonic()
        done = ask([HOST, "--probe-selftest", "hang"])          # hangs on purpose, with a limit of a second
        self.assertEqual((done.returncode, done.stdout), (TIMED_OUT, b""))
        self.assertLess(time.monotonic() - started, 10)

    def test_nobody_listens(self):
        process = subprocess.Popen([HOST, "--probe"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)
        process.stdout.close()
        self.assertEqual(process.wait(timeout=LIMIT_S), 1)

    def test_the_backend_is_told_where_the_probe_is(self):
        """A package made up here, under a name that is not ASCII: its backend writes down what it was told. WebView2 is
        "missing"; the question whether to use the browser is answered with yes, and what serves the browser must have
        been told the same."""
        package = temp_folder(self, " проба 检测")
        scripts = os.path.join(package, "launcher", "cognac")
        os.makedirs(scripts)
        host = shutil.copy(HOST, os.path.join(package, "CognacLauncher.exe"))
        told = "import os\nwith open(__file__ + '.txt', 'w', encoding='utf-8') as file:\n" \
               "    file.write(os.environ.get('COGNAC_NATIVE_HOST', '') + '.')\n"
        waits = "import sys\nsys.stdin.read()\n"                # until the window closes the pipe
        for name, code in (("pipe.py", told + waits), ("server.py", told)):
            with open(os.path.join(scripts, name), "w", encoding="utf-8") as file:
                file.write(code)

        def heard(name: str) -> str:
            path, deadline = os.path.join(scripts, name + ".txt"), time.monotonic() + 30
            while time.monotonic() < deadline:
                if os.path.isfile(path) and os.path.getsize(path):
                    with open(path, encoding="utf-8") as file:
                        return file.read()
                time.sleep(0.1)
            self.fail(f"{name} was not started")

        env = dict(os.environ, COGNAC_PYTHON=sys.executable, COGNAC_NATIVE_HOST="of another launcher",
                   WEBVIEW2_BROWSER_EXECUTABLE_FOLDER=os.path.join(package, "no-such-runtime"))
        process = subprocess.Popen([host, "--no-run"], env=env)
        try:
            self.assertEqual(heard("pipe.py"), host + ".")
            question, deadline = [], time.monotonic() + 40
            while not question and time.monotonic() < deadline and process.poll() is None:
                time.sleep(0.2)
                question = [window for name, window in windows_of(process.pid) if name == "#32770"]
            self.assertTrue(question, "no message about the missing WebView2 Runtime")
            ctypes.WinDLL("user32").PostMessageW(question[0], 0x0111, 6, 0)         # WM_COMMAND, IDYES
            self.assertEqual(process.wait(timeout=30), 0)
            self.assertEqual(heard("server.py"), host + ".")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()


@unittest.skipIf(WHY_NOT, WHY_NOT)
class SelfTest(ProbeTest):
    @classmethod
    def setUpClass(cls):
        cls.done = ask([HOST, "--probe-selftest"])
        cls.data = json.loads(cls.done.stdout.decode("utf-8"))
        cls.tables = cls.data["tables"]
        spec = importlib.util.spec_from_file_location("cognac_gpu_probe", GPU_PROBE)
        cls.original = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cls.original)

    def library(self, **calls):
        """The system's libraries of the original, replaced by `calls` (its WinDLL is the one of ctypes)."""
        return mock.patch.object(self.original.ctypes, "WinDLL", return_value=mock.Mock(**calls))

    def test_what_it_checks_itself(self):
        self.assertEqual(self.data["failures"], [])
        self.assertGreater(self.data["checks"], 30)
        self.assertEqual(self.done.returncode, 0)

    def test_every_character_and_numbers_of_every_size(self):
        """Read back and written again by Python's json the text is the same, escapes and digits included."""
        self.answer(self.done)
        codes = [*range(0xD800), *range(0xE000, 0x10000), *range(0x10000, 0x110000, 0x1001)]
        self.assertEqual(self.data["text"], "".join(map(chr, codes)))
        self.assertGreater(len(self.data["numbers"]), 50)

    def test_names_and_rounding(self):
        original, tables = self.original, self.tables
        for bus, name in tables["buses"]:
            raw = bytes(28) + bus.to_bytes(4, "little")
            self.assertEqual(name, original.parse_device_descriptor(raw)["bus"])
        for number, name in tables["architectures"]:
            self.assertEqual(name, original.NVML_ARCH.get(number, f"arch-{number}"))
        for umd, number in tables["drivers"]:
            self.assertEqual(number, original.nvidia_driver_from_umd(umd), umd)
        for bus, seeks, kind in tables["media"]:
            self.assertEqual(kind, original.media_kind(bus, seeks))
        for size, megabytes in tables["megabytes"]:
            self.assertEqual(megabytes, round(size / 1048576), size)
        for size, gigabytes in tables["gigabytes"]:
            self.assertEqual(gigabytes, round(size / 1024 ** 3, 1), size)
        self.assertEqual(tables["spaces"], [code for code in range(0x10000) if not chr(code).strip()])

    def test_cards(self):
        """Cards made up there, each described by both. Here Direct3D 12 is a fake that fills in what the original asks
        with: the structures come from the Windows SDK, so their sizes are checked on the way."""
        original = self.original
        for answers, description in self.tables["cards"]:
            def feature(_device, number, struct):
                words = answers.get(str(number))
                if words is None:
                    return False
                if number == original.FEATURE_FEATURE_LEVELS:
                    struct.MaxSupportedFeatureLevel = words
                elif number == original.FEATURE_SHADER_MODEL:
                    struct.value, = words
                else:
                    self.assertEqual(len(words), len(struct), f"D3D12_FEATURE {number}")
                    struct[:] = [word & 0xFFFFFFFF for word in words]
                return True

            def create(_adapter, _level, _iid, device):
                device._obj.value = 1
                return 0

            with self.library(D3D12CreateDevice=mock.Mock(side_effect=create)), \
                    mock.patch.object(original, "_feature", feature), mock.patch.object(original, "_release"):
                self.assertEqual(json.dumps(description), json.dumps(original.d3d12_caps(None)), answers)

    def test_drives(self):
        """Drives made up there: every bus, names that are missing, cut short, not ASCII or beyond the answer, and
        volumes that answer nothing. In none of the descriptions is the serial number each of them carries."""
        original = self.original
        sizes = collections.namedtuple("sizes", "total used free")
        for device, seeks, total, free, description in self.tables["drives"]:
            answers = {0: bytes.fromhex(device), 7: bytes.fromhex(seeks)}
            usage = {"side_effect": OSError} if total is None else {"return_value": sizes(total, total - free, free)}
            with self.library(**{"GetDriveTypeW.return_value": 3, "CreateFileW.return_value": 5}), \
                    mock.patch.object(original.os, "listdrives", return_value=["D:\\"], create=True), \
                    mock.patch.object(shutil, "disk_usage", **usage), \
                    mock.patch.object(original, "_query_property", lambda _handle, number, _size=1024: answers[number]):
                self.assertEqual(json.dumps(description), json.dumps(original.drives()[0]), device)
            self.assertNotIn("SERIAL", json.dumps(description))

    def test_power(self):
        for line, battery, description in self.tables["power"]:
            def status(reference):
                reference._obj.ACLineStatus, reference._obj.BatteryFlag = line, battery
                return 1

            with self.library(GetSystemPowerStatus=status):
                self.assertEqual(json.dumps(description), json.dumps(self.original.power()))

    def test_direct3d12_of_the_software_adapter(self):
        """A second Direct3D 12 on every PC, with other answers than a card's: the probes leave it out, so it is asked
        here, of the original by telling it that no adapter is a software one."""
        code = "import importlib.util, json, sys\n" \
               "spec = importlib.util.spec_from_file_location('gpu_probe', sys.argv[1])\n" \
               "probe = importlib.util.module_from_spec(spec)\n" \
               "spec.loader.exec_module(probe)\n" \
               "probe.DXGI_ADAPTER_FLAG_SOFTWARE = 0\n" \
               "sys.stdout.write(json.dumps(probe.dxgi_adapters(), ensure_ascii=False))\n"
        python = self.answer(ask([sys.executable, "-X", "utf8", "-I", "-c", code, GPU_PROBE]))
        native = self.data["adapters"]
        software = [adapter for adapter in native["adapters"] if adapter["software"]]
        self.assertTrue(software)
        for adapter in software:
            self.assertIn("feature_level", adapter["d3d12"])
            adapter["software"] = False                 # what the original was told
        self.assert_same(python, native)


if __name__ == "__main__":
    unittest.main(verbosity=1)
