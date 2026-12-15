"""TEST DATA, NOT REAL HARDWARE. Made-up PCs in the shape backend/gpu_probe.py prints, for the tests
(tests/test_cognac_machine.py, test_cognac_tuning.py, ...) and for the launcher's preview (`server.py --no-run
--hardware-fixture NAME`, tools/preview.py), where the page says in a banner that it shows test data.

Every value below is invented to look like what Windows reports for such a card (the memory sizes are those DXGI and
NVML give for it); none was read from the PC the launcher runs on, and none is ever used unless a fixture is asked
for by name. Standard library only.
"""
from __future__ import annotations

NOTE = "Тестовые данные (fixture), а не оборудование этого ПК"


def _adapter(index: int, name: str, vendor: int, device: int, subsys: int, dedicated: int, shared: int, luid: str,
             uma: bool | None = False, outputs: int = 1, driver: str = "32.0.16.1088", nvidia: str | None = None,
             d3d12: bool = True, software: bool = False) -> dict:
    entry = {"index": index, "name": name, "vendor_id": vendor, "device_id": device, "subsys_id": subsys, "revision": 0xA1,
             "dedicated_vram_mb": dedicated, "shared_memory_mb": shared, "software": software, "driver_umd": driver,
             "driver_nvidia": nvidia, "luid": luid, "outputs": [{"device": r"\\.\DISPLAY%d" % (n + 1), "attached": True}
                                                                for n in range(outputs)]}
    if d3d12 and not software:
        entry["d3d12"] = {"feature_level": "12_2", "shader_model": "6.8", "mesh_shader_tier": "1",
                          "raytracing_tier": "1.1", "uma": uma}
        if uma is None:
            entry["d3d12"].pop("uma")
    return entry


def _nvml(name: str, device: int, arch: str, total: int, index: int = 0) -> dict:
    return {"index": index, "name": name, "pci_device_id": (device << 16) | 0x10DE, "architecture": arch,
            "memory_total_mb": total, "memory_bus_bits": 128, "memory_clock_max_mhz": 8501, "pcie_gen_max": 4,
            "pcie_width_max": 8}


BASIC = {"index": 9, "name": "Microsoft Basic Render Driver", "vendor_id": 0x1414, "device_id": 0x8C, "subsys_id": 0,
         "dedicated_vram_mb": 0, "shared_memory_mb": 16000, "software": True, "driver_umd": None, "luid": "00000000:0000FFFF",
         "outputs": []}


def _pc(adapters: list, nvml: list | None, *, display=(2560, 1440, 144), battery: bool = False, cpu: str,
        cores: int, threads: int, ram: float, ram_free: float | None = None, driver: str | None = "610.88") -> dict:
    raw = {"probe_version": 1, "read_at": 1_797_300_000.0, "errors": {},
           "dxgi": {"adapters": adapters + [dict(BASIC)]},
           "nvml": {"devices": nvml, "driver": driver} if nvml else {"error": "nvml.dll not found (no NVIDIA driver)",
                                                                     "devices": []},
           "displays": [{"device": r"\\.\DISPLAY1", "adapter": adapters[0]["name"] if adapters else "", "monitor": "Fixture Monitor",
                         "width": display[0], "height": display[1], "refresh_hz": display[2], "bits": 32, "primary": True}],
           "drives": [{"drive": "C:", "bus": "nvme", "kind": "nvme", "model": "Fixture NVMe", "seek_penalty": False,
                       "total_gb": 931.5, "free_gb": 412.0}],
           "power": {"battery": battery, "on_ac": True}, "cpu_features": {"sse4_2": True, "avx": True, "avx2": True,
                                                                          "avx512f": False}}
    facts = {"source": "fixture", "read_at": 1_797_300_000.0, "cpu": cpu, "cores": cores, "threads": threads,
             "ram_gb": ram, "ram_free_gb": ram_free if ram_free is not None else round(ram * 0.6, 1),
             "commit_limit_gb": round(ram * 1.7, 1), "commit_free_gb": round(ram * 1.2, 1), "page_mode": "auto",
             "page_auto": True, "page_files": [], "drives": [{"drive": "C:", "free_gb": 412.0, "gb": 931.5}],
             "gpus": [{"name": a["name"], "driver": a.get("driver_umd") or "", "vram_gb": round(a["dedicated_vram_mb"] / 1024, 2),
                       "vendor": "nvidia" if a["vendor_id"] == 0x10DE else "other"} for a in adapters],
             "nvidia": None, "vram_gb": None, "vram_used_gb": None,
             "os": {"name": "Windows 11 Home", "version": "25H2", "build": "26300"}}
    return {"raw": raw, "facts": facts}


RTX3060 = _adapter(0, "NVIDIA GeForce RTX 3060", 0x10DE, 0x2504, 0x397D1462, 12115, 16327, "00000000:0000A1B2",
                   nvidia="610.88")
RTX4060 = _adapter(0, "NVIDIA GeForce RTX 4060", 0x10DE, 0x2882, 0x40F21458, 8018, 16327, "00000000:0000C3D4",
                   nvidia="610.88")
RTX4060_LAPTOP = _adapter(1, "NVIDIA GeForce RTX 4060 Laptop GPU", 0x10DE, 0x28E0, 0x16A31043, 8018, 8062,
                          "00000000:0000E5F6", outputs=0, nvidia="610.88")
IRIS_XE = _adapter(0, "Intel(R) Iris(R) Xe Graphics", 0x8086, 0x46A6, 0x16A31043, 128, 8062, "00000000:0000E111",
                   uma=True, driver="31.0.101.5186")
RADEON = _adapter(0, "AMD Radeon RX 7800 XT", 0x1002, 0x747E, 0x24141458, 16311, 16327, "00000000:0000B777",
                  driver="32.0.21013.1000")
ARC = _adapter(0, "Intel(R) Arc(TM) A770 Graphics", 0x8086, 0x56A0, 0x10208086, 16256, 16327, "00000000:0000A770",
               driver="32.0.101.6913")
RADEON_APU = _adapter(0, "AMD Radeon(TM) Graphics", 0x1002, 0x1638, 0x88531043, 512, 15848, "00000000:0000F0F0",
                      uma=True, driver="31.0.24033.1003")
UNKNOWN = _adapter(0, "Fixture Display Adapter X1", 0x1ED5, 0x0201, 0, 0, 0, "00000000:00001ED5", uma=None,
                   driver="1.0.0.1", d3d12=False)

FIXTURES = {
    "rtx3060": {"title": "RTX 3060 12 ГБ (эталон владельца)", **_pc(
        [RTX3060], [_nvml("NVIDIA GeForce RTX 3060", 0x2504, "ampere", 12288)],
        cpu="AMD Ryzen 7 5700X 8-Core Processor", cores=8, threads=16, ram=31.9)},
    "rtx4060": {"title": "RTX 4060 8 ГБ", **_pc(
        [RTX4060], [_nvml("NVIDIA GeForce RTX 4060", 0x2882, "ada", 8188)],
        cpu="Intel(R) Core(TM) i5-13400F", cores=10, threads=16, ram=31.8)},
    "rtx4060-laptop": {"title": "Ноутбук: RTX 4060 Laptop и встроенная Iris Xe", **_pc(
        [IRIS_XE, RTX4060_LAPTOP], [_nvml("NVIDIA GeForce RTX 4060 Laptop GPU", 0x28E0, "ada", 8188)],
        display=(1920, 1080, 144), battery=True, cpu="Intel(R) Core(TM) i7-12700H", cores=14, threads=20, ram=15.7)},
    "radeon": {"title": "Radeon RX 7800 XT 16 ГБ", **_pc(
        [RADEON], None, cpu="AMD Ryzen 5 7600 6-Core Processor", cores=6, threads=12, ram=31.2, driver=None)},
    "arc": {"title": "Intel Arc A770 16 ГБ", **_pc(
        [ARC], None, display=(1920, 1080, 60), cpu="Intel(R) Core(TM) i5-12400", cores=6, threads=12, ram=31.8,
        driver=None)},
    "integrated": {"title": "Только встроенная графика (Radeon Graphics)", **_pc(
        [RADEON_APU], None, display=(1920, 1080, 60), cpu="AMD Ryzen 5 5600G with Radeon Graphics", cores=6, threads=12,
        ram=15.4, driver=None)},
    "unknown": {"title": "Неизвестный адаптер", **_pc(
        [UNKNOWN], None, display=(1920, 1080, 60), cpu="Fixture CPU", cores=4, threads=8, ram=15.9, driver=None)},
    "two-discrete": {"title": "Две дискретные карты: RTX 4060 8 ГБ и RTX 3060 12 ГБ", **_pc(
        [RTX4060, dict(RTX3060, index=1, outputs=[])],
        [_nvml("NVIDIA GeForce RTX 4060", 0x2882, "ada", 8188, 0), _nvml("NVIDIA GeForce RTX 3060", 0x2504, "ampere", 12288, 1)],
        cpu="AMD Ryzen 9 5900X 12-Core Processor", cores=12, threads=24, ram=63.9)},
}


def fixture(name: str) -> dict:
    """{"name", "title", "note", "raw", "facts"} of one made-up PC; KeyError for a name there is none of."""
    found = FIXTURES[name]
    return {"name": name, "title": found["title"], "note": NOTE, "raw": found["raw"], "facts": found["facts"]}


# ---------------------------------------------------------------- a made-up runtime package and game folder
# For the tests and for tools/preview.py. Nothing here is a runtime: the "executable" is either a few hundred bytes
# of PE headers with the words the launcher looks for, or (runnable=True, the launch tests) a copy of Python's own
# venv launcher, which runs the file `run` of the package folder: a few lines that write down the arguments and the
# environment they were started with. The game is never started by any of it.

import json as _json
import os as _os
import shutil as _shutil
import struct as _struct
import sys as _sys

REPO = _os.path.dirname(_os.path.dirname(_os.path.dirname(_os.path.dirname(_os.path.abspath(__file__)))))
PACKAGE = _os.path.join(REPO, "runtime-src", "package")
GAME_EXE = "game_scarlett_master.exe"
WORDS = (b"pass --execute to start the title", b"--console <series-s|series-x>", b"COGNAC_CACHE_DIR",
         b"COGNAC_DATA_DIR")
BRAND = b"Cognac build"
# What the stand-in for Cognac.exe runs (the file `run` in the package folder): it writes dump.json there.
DUMP_SCRIPT = ("import json, os, sys\n"
               "env = {k: v for k, v in os.environ.items()\n"
               "       if k.startswith(('COGNAC_', 'LARP_', 'VICTORIA_')) or k == 'RUST_LOG'}\n"
               "with open('dump.json', 'w', encoding='utf-8') as f:\n"
               "    json.dump({'argv': sys.argv[1:], 'env': env, 'cwd': os.getcwd()}, f)\n")


def make_pe(path: str, words=(), size: int = 0) -> str:
    """A minimal 64-bit PE file: headers, an import table naming KERNEL32.dll, then `words`. Not a program."""
    lfanew, opt_size = 0x80, 240
    head = bytearray(0x400)
    head[0:2] = b"MZ"
    _struct.pack_into("<I", head, 0x3C, lfanew)
    head[lfanew:lfanew + 4] = b"PE\0\0"
    _struct.pack_into("<HHIIIHH", head, lfanew + 4, 0x8664, 1, 0, 0, 0, opt_size, 0x22)
    opt = lfanew + 24
    _struct.pack_into("<H", head, opt, 0x20B)
    _struct.pack_into("<H", head, opt + 68, 3)
    section = bytearray(0x400)
    _struct.pack_into("<I", section, 12, 0x1000 + 40)
    section[40:53] = b"KERNEL32.dll\0"
    _struct.pack_into("<II", head, opt + 112 + 8, 0x1000, 40)
    table = opt + opt_size
    head[table:table + 8] = b".rdata\0\0"
    _struct.pack_into("<IIII", head, table + 8, 0x400, 0x1000, 0x400, 0x400)
    body = bytes(head) + bytes(section) + b"\0" + b"\0".join(words) + b"\0"
    if size > len(body):
        body += b"\0" * (size - len(body))
    _os.makedirs(_os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(body)
    return path


def venv_launcher() -> str | None:
    """Python's own venv launcher (a small Windows program that starts python.exe with the arguments it was given),
    or None where this Python has none: the launch tests are skipped then."""
    path = _os.path.join(_sys.base_prefix, "Lib", "venv", "scripts", "nt", "venvlauncher.exe")
    return path if _os.name == "nt" and _os.path.isfile(path) else None


def fake_game(folder: str) -> str:
    """A folder with a file named like the game's executable (two bytes): enough for a path check, not a game."""
    _os.makedirs(folder, exist_ok=True)
    make_pe(_os.path.join(folder, GAME_EXE))
    return folder


def fake_package(root: str, features: list | None = None, label: str | None = None, experimental: bool = False,
                 settings: dict | str | bytes | None = None, runnable: bool = False, files=(), brand: bool = True,
                 build: str | None = "Cognac v9.9.9.9 - Fixture (made up)", user_env: str | None = None,
                 source: str | None = None) -> str:
    """A made-up Cognac runtime package in `root`: cognac-runtime.json, cognac-features.json when `features` is
    given (with `label`/`experimental`), the shipped bin\\launch.ps1 and tools\\presets (copies of
    runtime-src\\package), cognac-settings.json (`settings`: a dict, or the file's own text or bytes; the shipped
    one without it), `files` (paths under bin\\, each a few bytes: a library that "is there"), and bin\\Cognac.exe:
    PE headers with the runtime's words, or with runnable=True the stand-in that writes dump.json. `source`: another
    package's source folder to take bin\\launch.ps1, tools\\presets and cognac-settings.json from (an older release,
    Cognac Next) in place of runtime-src\\package; its own cognac-features.json is copied when `features` is None.
    Returns root."""
    source = source or PACKAGE
    bin_dir = _os.path.join(root, "bin")
    _os.makedirs(bin_dir, exist_ok=True)
    words = WORDS + ((BRAND,) if brand else ())
    exe = _os.path.join(bin_dir, "Cognac.exe")
    if runnable:
        _shutil.copyfile(venv_launcher(), exe)
        with open(exe, "ab") as f:      # after the program's own bytes: read by the launcher, never run
            f.write(b"\0" + b"\0".join(words) + b"\0")
        with open(_os.path.join(root, "pyvenv.cfg"), "w", encoding="utf-8") as f:
            f.write("home = %s\n" % _sys.base_prefix)
        with open(_os.path.join(root, "run"), "w", encoding="utf-8") as f:
            f.write(DUMP_SCRIPT)
        with open(_os.path.join(root, "nv-profile"), "w", encoding="utf-8") as f:
            f.write("")                 # `Cognac.exe nv-profile`: says nothing, so the script asks for nothing
    else:
        make_pe(exe, words=words, size=1024 * 1024 + 100)
    with open(_os.path.join(root, "cognac-runtime.json"), "wb") as f:
        f.write(b'{\n  "format": 1,\n  "runtime": "Cognac"\n}\n')
    if features is None and source != PACKAGE and _os.path.isfile(_os.path.join(source, "cognac-features.json")):
        _shutil.copyfile(_os.path.join(source, "cognac-features.json"), _os.path.join(root, "cognac-features.json"))
    if features is not None:
        declared = {"format": 1, "features": list(features)}
        if label:
            declared["label"] = label
        if experimental:
            declared["experimental"] = True
        with open(_os.path.join(root, "cognac-features.json"), "w", encoding="utf-8") as f:
            _json.dump(declared, f, ensure_ascii=False, indent=2)
    _shutil.copyfile(_os.path.join(source, "bin", "launch.ps1"), _os.path.join(bin_dir, "launch.ps1"))
    presets = _os.path.join(root, "tools", "presets")
    if not _os.path.isdir(presets):
        _shutil.copytree(_os.path.join(source, "tools", "presets"), presets)
    target = _os.path.join(root, "cognac-settings.json")
    if settings is None:
        _shutil.copyfile(_os.path.join(source, "cognac-settings.json"), target)
    elif isinstance(settings, (bytes, str)):
        with open(target, "wb") as f:
            f.write(settings if isinstance(settings, bytes) else settings.encode("utf-8"))
    else:
        with open(target, "w", encoding="utf-8") as f:
            _json.dump(settings, f, ensure_ascii=False, indent=2)
    for rel in files:
        path = _os.path.join(bin_dir, rel)
        _os.makedirs(_os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(b"made-up library, not a DLL")
    if build:
        with open(_os.path.join(root, "BUILD.txt"), "w", encoding="utf-8") as f:
            f.write(build + "\n")
    if user_env is not None:
        with open(_os.path.join(root, "user.env"), "w", encoding="utf-8") as f:
            f.write(user_env)
    return root


def read_dump(root: str) -> dict | None:
    """What the stand-in for Cognac.exe wrote when the package's script started it: {argv, env, cwd}; None when it
    was not started."""
    try:
        with open(_os.path.join(root, "dump.json"), encoding="utf-8") as f:
            return _json.load(f)
    except (OSError, ValueError):
        return None


POWERSHELL = _os.path.join(_os.environ.get("SystemRoot", r"C:\Windows"), "System32", "WindowsPowerShell", "v1.0",
                           "powershell.exe")
APPENDED_MARK = "; Appended by bin\\launch.ps1"


def can_start() -> bool:
    """Whether a made-up package's script can be run here against the stand-in: Windows PowerShell and Python's
    venv launcher are both there."""
    return venv_launcher() is not None and _os.path.isfile(POWERSHELL)


def script_command(root: str, game: str, *extra: str, mode: str = "clear", label: str = "fixture") -> list[str]:
    """The command a starter of the package runs (as Cognac.bat does, with the game folder given)."""
    return [POWERSHELL, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", _os.path.join(root, "bin", "launch.ps1"),
            "-GameDirectory", game, "-CognacMode", mode, "-Launcher", "-Label", label, "-SeriesS", *extra]


def run_start(argv: list, root: str, game: str, timeout: float = 180.0) -> dict:
    """Runs a start command of a made-up package (fake_package(runnable=True)) to its end and says what the
    stand-in for Cognac.exe was given: {code, out, err, started, argv, env (the package's and the game's folders
    written <root> and <game>), options (the options file the start left: data\\7952987A\\settings-ab.ini),
    appended (the lines the script added to it), session {file name: bytes} (the folder under logs\\runs)}."""
    import subprocess
    dump_path = _os.path.join(root, "dump.json")
    if _os.path.exists(dump_path):
        _os.remove(dump_path)
    done = subprocess.run([str(word) for word in argv], cwd=root, capture_output=True, timeout=timeout,
                          stdin=subprocess.DEVNULL, encoding="utf-8", errors="replace")
    dump = read_dump(root)

    def plain(text: str) -> str:
        return text.replace(root, "<root>").replace(game, "<game>")

    options = None
    try:
        with open(_os.path.join(root, "data", "7952987A", "settings-ab.ini"), encoding="utf-8", errors="replace") as f:
            options = f.read()
    except OSError:
        pass
    appended = []
    if options and APPENDED_MARK in options:
        appended = [line for line in options.split(APPENDED_MARK, 1)[1].splitlines()[1:] if line.strip()]
    session = {}
    runs = _os.path.join(root, "logs", "runs")
    if _os.path.isdir(runs):
        folders = sorted(_os.listdir(runs))
        if folders:
            newest = _os.path.join(runs, folders[-1])
            for name in sorted(_os.listdir(newest)):
                with open(_os.path.join(newest, name), "rb") as f:
                    session[name] = f.read()
    return {"code": done.returncode, "out": plain(done.stdout or ""), "err": plain(done.stderr or ""),
            "started": dump is not None, "argv": [plain(a) for a in (dump or {}).get("argv", [])],
            "env": {k: plain(v) for k, v in (dump or {}).get("env", {}).items()}, "options": options,
            "appended": appended, "session": session}


def script_program(path: str, script: str) -> str | None:
    """A small Windows program at `path` that runs `script` (Python) with the arguments it is given: the script
    launcher that comes with this Python (the one pip makes its commands of), with the script appended. For a
    stand-in of a program the launcher runs by its name (CognacLauncher.exe --probe). None where this Python has no
    such launcher: the tests that need one are skipped."""
    import glob
    import io
    import zipfile
    if _os.name != "nt":
        return None
    wheels = glob.glob(_os.path.join(_sys.base_prefix, "Lib", "ensurepip", "_bundled", "pip-*.whl"))
    for wheel in wheels:
        try:
            with zipfile.ZipFile(wheel) as archive:
                launcher = archive.read("pip/_vendor/distlib/t64.exe")
        except (OSError, KeyError, zipfile.BadZipFile):
            continue
        packed = io.BytesIO()
        with zipfile.ZipFile(packed, "w") as archive:
            archive.writestr("__main__.py", script)
        _os.makedirs(_os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(launcher + b"#!" + _sys.executable.encode("utf-8") + b"\r\n" + packed.getvalue())
        return path
    return None
