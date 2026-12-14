#!/usr/bin/env python3
"""The Cognac Launcher's runtime provider (launcher/cognac/backend/runtimes.py).

    python -I tests/test_cognac_runtimes.py

Nothing is ever run: every executable here is a small PE file written by the test (headers, an import table and the
words a runtime's help text carries, nothing else), or a copy of a Windows program renamed to look like a runtime.
Folders have spaces and non-ASCII letters in their names. Every file lives in a temp folder of its own.

Covered: the PE reader (64-bit, 32-bit, not a program, imports); a file's name decides nothing (a "leonida.exe"
without the command line, a renamed Windows program, a text file, a 32-bit build are all unsupported); the VIctory
executable adapter (settings from the .cmd beside it, the command line, the environment); missing DLLs and the Visual
C++ hint; a Leonida checkout (version, commit, build, switches the script lacks, DLSS files, no build with and without
cargo); a VIctory checkout; the status rules; remembering, switching, re-checking and forgetting runtimes through the
routes; the preflight stages; the launch plan and the runner using it; the scan of a folder; the launcher's own
places.

Real builds: set COGNAC_TEST_RUNTIMES to entries "path=>adapter:status" separated by ";" (status may be "*") and
each one is identified and checked against what it says. The launcher's own checkout is checked when it is one.
"""
from __future__ import annotations

import importlib.util
import json
import os
import shutil
import struct
import sys
import tempfile
import time
import types
import unittest
import unittest.mock

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BACKEND = os.path.join(REPO, "launcher", "cognac", "backend")


def _load(name: str, path: str):
    module = sys.modules.get(name)
    if module is not None:
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = _load("cognac_common", os.path.join(BACKEND, "common.py"))
runtimes = _load("cognac_runtimes_under_test", os.path.join(BACKEND, "runtimes.py"))
starters = _load("cognac_starters", os.path.join(BACKEND, "starters.py"))
runner = _load("cognac_runner_under_test", os.path.join(BACKEND, "runner.py"))
core = common.load_core()
common.set_language("en")

VICTORY_WORDS = (b"pass --execute to start the title", b"--console <series-s|series-x>", b"VICTORY_CACHE_DIR")
LEONIDA_WORDS = (b"pass --execute to start the title", b"--console <series-s|series-x>", b"LEONIDA_CACHE_DIR")
CLI_WORDS = (b"pass --execute to start the title", b"--console <series-s|series-x>")
# A fork the launcher has never heard of: its settings are ACME_*.
ACME_WORDS = CLI_WORDS + (b"ACME_CACHE_DIR", b"ACME_DATA_DIR", b"ACME_FRAME_RATE", b"ACME_DLSS_PATH")
MB = 1024 * 1024
BIG = MB + 100          # an executable a folder is searched for must be at least MIN_EXE_BYTES

# The starter of a fork package (bin\launch.ps1, called by series-s.cmd and series-x.cmd): the game folder from
# game-dir.txt, options from options.ini, its own environment, an argument list handed to Start-Process.
FORK_LAUNCH = r"""# a fork package's starter, written for this test
param([switch]$SeriesS, [switch]$Long)
$ErrorActionPreference = 'Stop'
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin

$gameDir = (Get-Content (Join-Path $here 'game-dir.txt') -TotalCount 1).Trim()
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path $title)) { throw "no game at ${title}" }

$ini = Join-Path $here 'options.ini'
$opt = @{ frame_rate = '30'; stream_budget = 'default' }
if (Test-Path $ini) {
    foreach ($line in Get-Content $ini) {
        $t = ($line -replace '[;#].*$', '').Trim()
        if (-not $t) { continue }
        $k, $v = $t -split '=', 2 | ForEach-Object { $_.Trim().ToLowerInvariant() }
        if ($null -eq $v -or -not $opt.ContainsKey($k)) { throw "${ini}: not an option: $line" }
        $opt[$k] = $v
    }
}

Get-ChildItem env:ACME_* | ForEach-Object { Remove-Item "env:$($_.Name)" }
$env:ACME_CACHE_DIR = Join-Path $here 'cache'
$env:ACME_DATA_DIR = Join-Path $here 'data'
$env:ACME_FRAME_RATE = $opt['frame_rate']
$env:ACME_DLSS_PATH = Join-Path $bin 'dlss'
$env:ACME_MODE = 'fast'
# $env:ACME_HIDDEN = '1'
New-Item -ItemType Directory -Force $env:ACME_CACHE_DIR, $env:ACME_DATA_DIR | Out-Null
Set-Location $here
$a = @('run', "`"$title`"", '--execute')
if ($SeriesS) { $a += @('--console', 'series-s') }
if ($opt['stream_budget'] -ne 'default') { $a += @('--stream-budget', $opt['stream_budget']) }
$a += '--'
if (-not $Long) { $a += '-quickStart' }
$p = Start-Process -FilePath (Join-Path $bin 'acme.exe') -ArgumentList $a -NoNewWindow -PassThru
$p.WaitForExit()
exit $p.ExitCode
"""


def make_pe(path: str, *, x64: bool = True, imports=("KERNEL32.dll",), words=(), size: int = 0) -> str:
    """A minimal PE file: the DOS and PE headers, one section with an import table naming `imports`, then `words`."""
    machine, magic, opt_size = (0x8664, 0x20B, 240) if x64 else (0x14C, 0x10B, 224)
    lfanew = 0x80
    head = bytearray(0x400)
    head[0:2] = b"MZ"
    struct.pack_into("<I", head, 0x3C, lfanew)
    head[lfanew:lfanew + 4] = b"PE\0\0"
    struct.pack_into("<HHIIIHH", head, lfanew + 4, machine, 1, 0, 0, 0, opt_size, 0x22)
    opt = lfanew + 24
    struct.pack_into("<H", head, opt, magic)
    struct.pack_into("<H", head, opt + 68, 3)
    section = bytearray(0x400)
    cursor = 20 * (len(imports) + 1)
    for i, name in enumerate(imports):
        struct.pack_into("<I", section, 20 * i + 12, 0x1000 + cursor)
        raw = name.encode("ascii") + b"\0"
        section[cursor:cursor + len(raw)] = raw
        cursor += len(raw)
    if x64:
        struct.pack_into("<II", head, opt + 112 + 8, 0x1000, 20 * (len(imports) + 1))
    table = opt + opt_size
    head[table:table + 8] = b".rdata\0\0"
    struct.pack_into("<IIII", head, table + 8, 0x400, 0x1000, 0x400, 0x400)
    body = bytes(head) + bytes(section) + b"\0" + b"\0".join(words) + b"\0"
    if size > len(body):
        body += b"\0" * (size - len(body))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(body)
    return path


def write(path: str, text: str) -> str:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\r\n") as f:
        f.write(text)
    return path


def leonida_checkout(root: str, *, params=("Game", "Data", "SeriesS", "SeriesX", "Dlss", "NoDlss"),
                     build: str | None = "release", words=LEONIDA_WORDS, dlss: bool = False) -> str:
    lines = []
    for name in params:
        kind = "[switch]" if name.startswith(("Series", "No")) else "[string]"
        lines.append(f"    {kind}${name}")
    write(os.path.join(root, "scripts", "play-d3d12.ps1"),
          "# a launch script stand-in\nparam(\n" + ",\n".join(lines) + "\n)\nWrite-Host \"nothing\"\n")
    write(os.path.join(root, "d3d12", "Cargo.toml"), '[workspace.package]\nversion = "0.3.1"\nedition = "2021"\n')
    os.makedirs(os.path.join(root, ".git", "refs", "heads"), exist_ok=True)
    write(os.path.join(root, ".git", "HEAD"), "ref: refs/heads/main\n")
    write(os.path.join(root, ".git", "refs", "heads", "main"), "abcdef0123456789abcdef0123456789abcdef01\n")
    if build:
        exe = make_pe(os.path.join(root, "d3d12", "target", build, "leonida.exe"), words=words)
        write(os.path.join(os.path.dirname(exe), "built-with.txt"), "rustc 1.90.0\n")
    if dlss:
        make_pe(os.path.join(root, "d3d12", "nvidia-sdk", "DLSS", "lib", "Windows_x86_64", "rel", "nvngx_dlss.dll"))
    return root


def victory_package(folder: str, name: str = "victory-test build.exe", cmd: bool = True, **kw) -> str:
    exe = make_pe(os.path.join(folder, name), words=VICTORY_WORDS, **kw)
    if cmd:
        write(os.path.join(folder, "Play-VIctory.cmd"),
              "@echo off\n"
              'set "VICTORY_GAME_DIR=%~dp0game"\n'
              'set "VICTORY_DLSS=quality"\n'
              'set "VICTORY_CACHE_DIR=%COGNAC_TEST_BASE%\\cache"\n'
              f'"%~dp0{name}" run "%VICTORY_GAME_DIR%\\game_scarlett_master.exe" --console series-s --execute\n')
    return exe


def fork_package(root: str, *, game: str | None, options: str = "; options\nframe_rate = 40\nstream_budget = 1500\n",
                 folders: bool = True, words=ACME_WORDS, **kw) -> str:
    """A fork package as forks ship them: bin\\acme.exe, series-s.cmd and series-x.cmd calling bin\\launch.ps1,
    options.ini and game-dir.txt at the top. Returns the executable."""
    exe = make_pe(os.path.join(root, "bin", "acme.exe"), words=words, size=BIG, **kw)
    write(os.path.join(root, "series-s.cmd"),
          '@echo off\npowershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\\launch.ps1" -SeriesS %*\npause\n')
    write(os.path.join(root, "series-x.cmd"),
          '@echo off\npowershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\\launch.ps1" %*\npause\n')
    write(os.path.join(root, "bin", "launch.ps1"), FORK_LAUNCH)
    write(os.path.join(root, "options.ini"), options)
    if game is not None:
        write(os.path.join(root, "game-dir.txt"), game + "\n")
    if folders:
        for sub in ("cache", "data", os.path.join("bin", "dlss")):
            os.makedirs(os.path.join(root, sub), exist_ok=True)
    return exe


def fork_argv(exe: str, game: str, console: str, budget: str | None = "1500", quick: bool = True) -> list[str]:
    """What bin\\launch.ps1 of fork_package() hands to the runtime."""
    argv = [exe, "run", os.path.join(game, "game_scarlett_master.exe"), "--execute"]
    if console == "series-s":
        argv += ["--console", "series-s"]
    if budget is not None:
        argv += ["--stream-budget", budget]
    return argv + ["--"] + (["-quickStart"] if quick else [])


def fork_env(root: str, frame_rate: str = "40") -> dict:
    """The settings bin\\launch.ps1 of fork_package() sets."""
    return {"ACME_CACHE_DIR": os.path.join(root, "cache"), "ACME_DATA_DIR": os.path.join(root, "data"),
            "ACME_FRAME_RATE": frame_rate, "ACME_DLSS_PATH": os.path.join(root, "bin", "dlss"), "ACME_MODE": "fast"}


def tree_state(root: str) -> dict:
    """Every file and folder of `root` with its size and time: the same before and after = nothing was written."""
    out = {}
    for folder, dirs, files in os.walk(root):
        for name in dirs + files:
            path = os.path.join(folder, name)
            stat = os.stat(path)
            out[os.path.relpath(path, root)] = (stat.st_size if name in files else -1, stat.st_mtime_ns)
    return out


def fake_config(console: str = "series-s", command=None):
    def play_command(ctx, prepare_only=False):
        words = command or ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                            os.path.join(ctx.repo, "scripts", "play-d3d12.ps1"), "-Game", ctx.game_dir(), "-SeriesS"]
        return list(words) + (["-PrepareOnly"] if prepare_only else [])
    return types.SimpleNamespace(play_command=play_command, describe=lambda ctx: {"console": console},
                                 options=lambda ctx: {"profile": "performance"})


class Case(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac runtimes Тест ")
        self.app = os.path.join(self.tmp, "Cognac приложение")
        os.makedirs(self.app)
        self.ctx = common.Context(repo=self.app, settings_dir=os.path.join(self.tmp, "settings"), can_run=False,
                                  core=core)
        self.ctx.modules["config"] = fake_config()
        self.game = os.path.join(self.tmp, "Игра GTA", "Xbox copy")
        make_pe(os.path.join(self.game, runtimes.GAME_EXE))
        self.ctx.update_settings(game_dir=self.game)
        self.routes = runtimes.routes(self.ctx)

    def tearDown(self):
        for _ in range(40):     # a file just written can be held a moment by a scanner on Windows
            shutil.rmtree(self.tmp, ignore_errors=True)
            if not os.path.exists(self.tmp):
                break
            time.sleep(0.05)

    def post(self, action: str, body: dict | None = None):
        return self.routes[("POST", "/api/runtimes/" + action)](body or {})

    def get(self, action: str, query: dict | None = None):
        return self.routes[("GET", "/api/runtimes/" + action)](query or {})

    def problems_text(self, record: dict) -> str:
        return " ".join(f"{p['text']} {p.get('fix') or ''}" for p in record.get("problems") or [])


class ReadingFiles(Case):
    def test_the_pe_reader(self):
        exe = make_pe(os.path.join(self.tmp, "a.exe"), imports=("KERNEL32.dll", "vcruntime140.dll"))
        info = runtimes.pe_info(exe)
        self.assertTrue(info["ok"] and info["x64"])
        self.assertEqual(info["imports"], ["KERNEL32.dll", "vcruntime140.dll"])
        info = runtimes.pe_info(make_pe(os.path.join(self.tmp, "b.exe"), x64=False))
        self.assertTrue(info["ok"])
        self.assertFalse(info["x64"])
        info = runtimes.pe_info(write(os.path.join(self.tmp, "c.exe"), "echo not a program"))
        self.assertFalse(info["ok"])
        self.assertIn("MZ", info["why"])

    def test_markers_and_hash(self):
        exe = make_pe(os.path.join(self.tmp, "a.exe"), words=VICTORY_WORDS)
        found = runtimes.find_markers(exe, runtimes.CLI_MARKERS)
        self.assertTrue(all(found.values()))
        sha = runtimes.sha256_of(exe)
        self.assertEqual(len(sha), 64)
        stat = os.stat(exe)
        cached = {"size": stat.st_size, "mtime_ns": stat.st_mtime_ns, "sha256": "f" * 64}
        self.assertEqual(runtimes.sha256_of(exe, cached), "f" * 64, "an unchanged file is not read again")

    def test_script_params(self):
        script = write(os.path.join(self.tmp, "s.ps1"),
                       "<# help #>\nparam(\n  [Parameter(Mandatory)][string]$Game,\n  [switch]$SeriesS,\n"
                       "  [ValidateSet('a','b')][string]$Dlss = 'a',\n  [int]$FpsCap = $null\n)\n$x = 1\n")
        self.assertEqual(runtimes.script_params(script),
                         {"Game": "value", "SeriesS": "switch", "Dlss": "value", "FpsCap": "value"})
        self.assertEqual(runtimes.script_params(write(os.path.join(self.tmp, "n.ps1"), "Write-Host 1\n")), {})
        self.assertIsNone(runtimes.script_params(os.path.join(self.tmp, "missing.ps1")))

    def test_cmd_settings(self):
        folder = os.path.join(self.tmp, "pkg dir")
        victory_package(folder)
        write(os.path.join(folder, "other.cmd"), 'set "VICTORY_X=1"\nother.exe --execute\n')
        with unittest.mock.patch.dict(os.environ, {"COGNAC_TEST_BASE": "E:\\Base"}):
            settings, name = runtimes.cmd_settings(folder, "victory-test build.exe", "victory")
        self.assertEqual(name, "Play-VIctory.cmd")
        self.assertEqual(settings, {"VICTORY_DLSS": "quality", "VICTORY_CACHE_DIR": "E:\\Base\\cache"},
                         "the game folder is the launcher's to pass; %VAR% is expanded")
        self.assertEqual(runtimes.cmd_settings(folder, "nothing.exe", "victory"), ({}, None))

    def test_git_commit_and_version(self):
        root = leonida_checkout(os.path.join(self.tmp, "co"))
        self.assertEqual(runtimes.git_commit(root), "abcdef0")
        self.assertEqual(runtimes.cargo_version(os.path.join(root, "d3d12", "Cargo.toml")), "0.3.1")
        os.remove(os.path.join(root, ".git", "refs", "heads", "main"))
        write(os.path.join(root, ".git", "packed-refs"), "# pack-refs\n1234567890abcdef refs/heads/main\n")
        self.assertEqual(runtimes.git_commit(root), "1234567")
        self.assertIsNone(runtimes.git_commit(self.tmp))


class NamesDecideNothing(Case):
    def assert_unsupported(self, path: str, words: str):
        records = runtimes.identify(path)
        self.assertEqual(len(records), 1, path)
        self.assertEqual(records[0]["status"], "unsupported")
        self.assertIn(words, self.problems_text(records[0]))
        return records[0]

    def test_a_leonida_exe_without_the_command_line(self):
        exe = make_pe(os.path.join(self.tmp, "leonida.exe"), words=(b"LEONIDA_CACHE_DIR",))
        record = self.assert_unsupported(exe, "does not have the runtime command line")
        self.assertEqual(record["adapter"], "leonida-cli")
        self.assertIn("A file name alone says nothing", self.problems_text(record))

    def test_a_renamed_windows_program(self):
        notepad = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"), "System32", "notepad.exe")
        if not os.path.isfile(notepad):
            self.skipTest("no notepad.exe")
        copy = os.path.join(self.tmp, "victory.exe")
        shutil.copyfile(notepad, copy)
        self.assert_unsupported(copy, "does not have the runtime command line")

    def test_a_text_file_named_exe(self):
        self.assert_unsupported(write(os.path.join(self.tmp, "victory.exe"), "MZ? no"), "not a Windows program")

    def test_a_32_bit_build(self):
        exe = make_pe(os.path.join(self.tmp, "victory32.exe"), x64=False, words=VICTORY_WORDS)
        self.assert_unsupported(exe, "not a 64-bit")

    def test_a_build_of_another_family(self):
        exe = make_pe(os.path.join(self.tmp, "x.exe"), words=VICTORY_WORDS)
        check = runtimes.check_cli_exe(exe, "leonida")
        self.assertEqual(check["problems"], [], "another family's settings prefix is a limit, not a refusal")
        self.assertTrue(any("VICTORY_*" in str(l) and "LEONIDA_*" in str(l) for l in check["limits"]), check["limits"])
        self.assertEqual(runtimes.check_cli_exe(exe)["family"], "victory")

    def test_files_that_are_not_runtimes_are_not_listed(self):
        self.assertEqual(runtimes.identify(write(os.path.join(self.tmp, "notes.txt"), "x")), [])
        self.assertEqual(runtimes.identify(os.path.join(self.tmp, "missing folder")), [])
        empty = os.path.join(self.tmp, "empty dir")
        os.makedirs(empty)
        make_pe(os.path.join(empty, "tool.exe"), size=MB + 10)      # a program, but not a runtime
        self.assertEqual(runtimes.identify(empty), [])


class VictoryExecutable(Case):
    def test_a_package_with_its_cmd(self):
        folder = os.path.join(self.tmp, "VIctory пакет 1.2")
        exe = victory_package(folder)
        with unittest.mock.patch.dict(os.environ, {"COGNAC_TEST_BASE": "E:\\Base"}):
            records = runtimes.identify(exe)
        self.assertEqual(len(records), 1)
        record = records[0]
        self.assertEqual(record["adapter"], "victory-cli")
        self.assertEqual(record["status"], "partial", self.problems_text(record))
        self.assertEqual(record["identity"]["settings_file"], "Play-VIctory.cmd")
        self.assertEqual(record["env"]["VICTORY_DLSS"], "quality")
        self.assertEqual(len(record["sha256"]), 64)
        self.assertIn("#" + record["sha256"][:8], record["label"])
        self.assertTrue(any("Play-VIctory.cmd" in str(limit) for limit in record["limits"]))

    def test_the_folder_finds_the_executable(self):
        folder = os.path.join(self.tmp, "VIctory folder")
        victory_package(folder, size=MB + 100)
        records = runtimes.identify(folder)
        self.assertEqual([r["adapter"] for r in records], ["victory-cli"])

    def test_without_a_cmd_the_defaults_are_said(self):
        exe = victory_package(os.path.join(self.tmp, "bare"), cmd=False)
        record = runtimes.identify(exe)[0]
        self.assertEqual(record["status"], "partial")
        self.assertTrue(any("built-in defaults" in str(limit) for limit in record["limits"]))

    def test_missing_dlls(self):
        folder = os.path.join(self.tmp, "deps")
        exe = victory_package(folder, imports=("KERNEL32.dll", "cognac_test_missing.dll"))
        record = runtimes.identify(exe)[0]
        self.assertEqual(record["status"], "unsupported")
        self.assertIn("cognac_test_missing.dll", self.problems_text(record))
        self.assertEqual(record["limits"], [], "limits matter only to a runtime that can start")
        make_pe(os.path.join(folder, "cognac_test_missing.dll"))
        self.assertEqual(runtimes.inspect(record)["status"], "partial", "the DLL beside it is found")
        exe = victory_package(os.path.join(self.tmp, "vc"), imports=("KERNEL32.dll", "vcruntime999.dll"))
        self.assertIn("Visual C++ Redistributable", self.problems_text(runtimes.identify(exe)[0]))

    def test_the_launch_command(self):
        exe = victory_package(os.path.join(self.tmp, "VIctory пакет"))
        with unittest.mock.patch.dict(os.environ, {"COGNAC_TEST_BASE": "E:\\Base"}):
            runtimes.remember(self.ctx, runtimes.identify(exe), "manual", activate=True)
        self.ctx.modules["config"] = fake_config(console="series-x")
        plan = runtimes.launch_plan(self.ctx)
        self.assertEqual(plan["argv"], [exe, "run", os.path.join(self.game, runtimes.GAME_EXE), "--console",
                                        "series-x", "--execute"])
        self.assertEqual(plan["cwd"], os.path.dirname(exe))
        self.assertEqual(plan["env"]["VICTORY_CACHE_DIR"], "E:\\Base\\cache", "the package's own setting wins")
        self.assertEqual(plan["env"]["VICTORY_DLSS"], "quality")
        self.assertNotIn("VICTORY_GAME_DIR", plan["env"])
        self.assertEqual(plan["adapter"], "victory-cli")
        with self.assertRaises(common.ApiError) as caught:
            runtimes.launch_plan(self.ctx, prepare=True)
        self.assertEqual(caught.exception.details.get("stage"), "runtime")

    def test_the_runner_starts_through_the_runtime(self):
        exe = victory_package(os.path.join(self.tmp, "VIctory пакет"))
        runtimes.remember(self.ctx, runtimes.identify(exe), "manual", activate=True)
        self.ctx.modules["runtimes"] = runtimes
        hooks = runner.Hooks(core)
        hooks.spawn = lambda *a, **k: self.fail("nothing may be spawned here")
        hooks.open_process = lambda pid: None
        supervisor = runner.Supervisor(hooks)
        supervisor.attach(self.ctx)
        answer = supervisor.play({})
        self.assertTrue(answer["preview"])
        self.assertEqual(answer["would_run"][0], exe)
        self.assertEqual(answer["would_run"][-3:], ["--console", "series-s", "--execute"])


class LeonidaCheckout(Case):
    def test_identity_and_status(self):
        root = leonida_checkout(os.path.join(self.tmp, "Leonida пакет"))
        records = runtimes.identify(root)
        self.assertEqual(len(records), 1)
        record = records[0]
        self.assertEqual(record["adapter"], "leonida-script")
        self.assertEqual((record["version"], record["build"], record["identity"]["commit"]),
                         ("0.3.1", "release", "abcdef0"))
        self.assertEqual(record["identity"]["builds"]["release"]["built_with"], "rustc 1.90.0")
        self.assertEqual(record["status"], "partial", self.problems_text(record))
        limits = " ".join(str(limit) for limit in record["limits"])
        self.assertIn("-Sharpen", limits, "the switches this script lacks are named")
        self.assertIn("DLSS", limits)
        exe = os.path.join(root, "d3d12", "target", "release", "leonida.exe")
        self.assertEqual(runtimes.identify(exe)[0]["adapter"], "leonida-script",
                         "an executable inside a checkout is that checkout's runtime")

    def test_a_full_package_is_supported(self):
        root = leonida_checkout(os.path.join(self.tmp, "full"), params=runtimes.LeonidaScript.LAUNCHER_SWITCHES,
                                dlss=True)
        record = runtimes.identify(root)[0]
        self.assertEqual(record["status"], "supported", (self.problems_text(record), record["limits"]))

    def test_a_script_of_another_project(self):
        root = leonida_checkout(os.path.join(self.tmp, "other"), params=("Exe", "Console"))
        record = runtimes.identify(root)[0]
        self.assertEqual(record["status"], "unsupported")
        self.assertIn("-Game", self.problems_text(record))

    def test_a_build_without_the_command_line(self):
        root = leonida_checkout(os.path.join(self.tmp, "bad build"), words=(b"LEONIDA_X",))
        record = runtimes.identify(root)[0]
        self.assertEqual(record["status"], "unsupported")
        self.assertIn("command line", self.problems_text(record))

    def test_no_build(self):
        root = leonida_checkout(os.path.join(self.tmp, "src only"), build=None)
        real = shutil.which
        with unittest.mock.patch.object(runtimes.shutil, "which", lambda n: None if n == "cargo" else real(n)):
            record = runtimes.identify(root)[0]
        self.assertEqual(record["status"], "unsupported")
        self.assertIn("no leonida.exe build", self.problems_text(record))
        with unittest.mock.patch.object(runtimes.shutil, "which", lambda n: "C:\\cargo.exe" if n == "cargo" else real(n)):
            record = runtimes.identify(root)[0]
        self.assertEqual(record["status"], "partial")
        self.assertTrue(any("builds leonida.exe with cargo" in str(limit) for limit in record["limits"]))

    def test_switches_the_script_lacks_are_left_out(self):
        root = leonida_checkout(os.path.join(self.tmp, "old script"), params=("Game", "SeriesS", "SeriesX", "Data"))
        runtimes.remember(self.ctx, runtimes.identify(root), "manual", activate=True)
        script = os.path.join(root, "scripts", "play-d3d12.ps1")
        self.ctx.modules["config"] = fake_config(command=[
            "powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, "-Game", self.game, "-SeriesS",
            "-Sharpen", "0.4", "-NewThing", "-Data", "D:\\data dir"])
        plan = runtimes.launch_plan(self.ctx)
        self.assertEqual(plan["dropped"], ["-Sharpen", "-NewThing"])
        self.assertEqual(plan["argv"][plan["argv"].index("-File"):],
                         ["-File", script, "-Game", self.game, "-SeriesS", "-Data", "D:\\data dir"])
        self.assertTrue(os.path.isabs(plan["argv"][0]), "PowerShell by its full path, not looked up on PATH")
        self.assertEqual(plan["cwd"], root)
        self.assertEqual(self.ctx.repo, root, "the launcher points at the active checkout")


class VictoryCheckout(Case):
    def test_checkout(self):
        root = os.path.join(self.tmp, "VIctory src")
        write(os.path.join(root, "scripts", "play.ps1"), "param([string]$Exe, [string]$Console, [string]$Build)\n")
        write(os.path.join(root, "Cargo.toml"), '[workspace.package]\nversion = "0.9.0"\n')
        os.makedirs(os.path.join(root, "apps", "victory"))
        record = runtimes.identify(root)[0]
        self.assertEqual(record["adapter"], "victory-script")
        self.assertEqual(record["status"], "unsupported")
        self.assertIn("no build", self.problems_text(record))
        make_pe(os.path.join(root, "target", "diag", "victory.exe"), words=VICTORY_WORDS)
        with unittest.mock.patch.object(runtimes, "pwsh_exe", lambda: "C:\\pwsh.exe"):
            record = runtimes.identify(root)[0]
        self.assertEqual((record["status"], record["build"], record["version"]), ("partial", "diag", "0.9.0"))
        with unittest.mock.patch.object(runtimes, "pwsh_exe", lambda: None):
            record = runtimes.identify(root)[0]
        self.assertEqual(record["status"], "unsupported")
        self.assertIn("PowerShell 7", self.problems_text(record))


class Registry(Case):
    def test_remember_switch_recheck_forget(self):
        first = victory_package(os.path.join(self.tmp, "one"))
        second = leonida_checkout(os.path.join(self.tmp, "two"))
        bad = make_pe(os.path.join(self.tmp, "three", "leonida.exe"))
        self.assertIsNone(self.get("list")["active"])
        added = runtimes._add_path(self.ctx, first, "manual")
        self.assertEqual(len(added["added"]), 1)
        self.assertEqual(added["active"], added["added"][0], "the first usable runtime becomes the active one")
        runtimes._add_path(self.ctx, second, "manual")
        runtimes._add_path(self.ctx, bad, "manual")
        listing = self.get("list")
        self.assertEqual(len(listing["runtimes"]), 3)
        by_path = {r["path"]: r for r in listing["runtimes"]}
        self.assertEqual(listing["active"], by_path[first]["id"], "adding more does not switch")
        self.assertEqual(listing["runtimes"][0]["path"], first, "the active one is listed first")
        self.assertEqual({r["status_text"] for r in listing["runtimes"]},
                         {"Partially supported", "Unsupported"})

        answer = self.post("activate", {"id": by_path[second]["id"]})
        self.assertEqual(answer["active"], by_path[second]["id"])
        self.assertEqual(self.ctx.repo, second)
        with self.assertRaises(common.ApiError) as caught:
            self.post("activate", {"id": by_path[bad]["id"]})
        self.assertEqual(caught.exception.status, 409)
        self.assertEqual(self.get("list")["active"], by_path[second]["id"], "an unsupported one is never active")

        # Stored to disk and read back by a launcher started again.
        again = common.Context(repo=self.app, settings_dir=self.ctx.settings_dir, can_run=False, core=core)
        self.assertEqual(runtimes.load(again)["active"], by_path[second]["id"])

        shutil.rmtree(second)
        answer = self.post("recheck", {})
        self.assertEqual({r["path"]: r["status"] for r in answer["runtimes"]}[second], "unsupported")
        self.assertEqual(self.ctx.repo, self.app, "a gone checkout is not where the launcher looks")

        answer = self.post("forget", {"id": by_path[second]["id"]})
        self.assertEqual(answer["active"], by_path[first]["id"], "forgetting the active one picks another usable one")
        self.assertEqual(len(answer["runtimes"]), 2)
        with self.assertRaises(common.ApiError):
            self.post("forget", {"id": "nope"})

    def test_texts_follow_the_language(self):
        exe = victory_package(os.path.join(self.tmp, "lang"), cmd=False)
        runtimes._add_path(self.ctx, exe, "manual")
        english = self.get("list")["runtimes"][0]
        try:
            common.set_language("ru")
            catalog = common._i18n._catalogs["ru"]
            russian = common.localize(self.get("list"))["runtimes"][0]      # as the server sends it
        finally:
            common.set_language("en")
        self.assertEqual(russian["status_text"], catalog["Partially supported"])
        self.assertEqual(russian["limits"][-1], catalog[str(english["limits"][-1])],
                         "a runtime checked in English is said in Russian once the language changes")
        self.assertEqual(russian["sha256"], english["sha256"])
        self.assertEqual(self.get("list")["runtimes"][0]["limits"], english["limits"])

    def test_a_folder_without_a_runtime_is_said(self):
        empty = os.path.join(self.tmp, "nothing here")
        os.makedirs(empty)
        with self.assertRaises(common.ApiError) as caught:
            runtimes._add_path(self.ctx, empty, "manual")
        self.assertEqual(caught.exception.status, 404)

    def test_the_dialog_cancelled(self):
        self.ctx.pick_folder = lambda *a, **k: None
        self.assertTrue(self.post("add", {"kind": "folder"})["cancelled"])
        picked = os.path.join(self.tmp, "picked folder")
        victory_package(picked, size=MB + 100)
        self.ctx.pick_folder = lambda *a, **k: picked
        self.assertEqual(len(self.post("add", {"kind": "folder"})["added"]), 1)
        self.ctx.pick_file = lambda *a, **k: ""
        self.assertTrue(self.post("add", {"kind": "file"})["cancelled"])

    def test_the_launcher_s_own_places(self):
        bundled = os.path.join(self.app, "runtime", "VIctory 1.0")
        victory_package(bundled, size=MB + 100)
        runtimes.start(self.ctx)
        listing = self.get("list")
        self.assertEqual(len(listing["runtimes"]), 1)
        self.assertEqual(listing["runtimes"][0]["source"], "bundled")
        self.assertTrue(listing["runtimes"][0]["active"])

    def test_a_runtime_given_at_start(self):
        exe = victory_package(os.path.join(self.tmp, "given"))
        self.ctx.runtime_argument = exe
        runtimes.start(self.ctx)
        listing = self.get("list")
        self.assertEqual(listing["runtimes"][0]["source"], "argument")
        self.assertTrue(listing["runtimes"][0]["active"])

    def test_a_broken_registry_file_is_an_empty_one(self):
        os.makedirs(self.ctx.settings_dir, exist_ok=True)
        with open(os.path.join(self.ctx.settings_dir, "runtimes.json"), "w", encoding="utf-8") as f:
            f.write("{ broken")
        self.assertEqual(self.get("list")["runtimes"], [])
        with open(os.path.join(self.ctx.settings_dir, "runtimes.json"), "w", encoding="utf-8") as f:
            json.dump({"runtimes": [1, 2]}, f)
        self.assertEqual(self.get("list")["runtimes"], [])


class Diagnostics(Case):
    def test_the_report_names_the_runtime_but_not_its_folder(self):
        maintenance = _load("cognac_maintenance_under_test", os.path.join(BACKEND, "maintenance.py"))
        folder = os.path.join(self.tmp, "Private Name Folder", "VIctory пакет")
        exe = victory_package(folder)
        runtimes.remember(self.ctx, runtimes.identify(exe), "manual", activate=True)
        self.ctx.modules["runtimes"] = runtimes
        text = maintenance.diagnostics_report(self.ctx, home="C:\\Users\\Nobody", facts={})
        self.assertIn("Active runtime: VIctory (executable); Partially supported", text)
        self.assertIn("Runtimes known: 1 (supported 0, partially 1, unsupported 0)", text)
        self.assertIn(runtimes.sha256_of(exe)[:16], text)
        self.assertNotIn("Private Name Folder", text)
        self.assertNotIn(self.tmp, text)
        del self.ctx.modules["runtimes"]
        self.assertNotIn("Active runtime", maintenance.diagnostics_report(self.ctx, home="C:\\Users\\Nobody", facts={}))


class Preflight(Case):
    def stages(self, prepare: bool = False) -> list:
        return [(p["stage"], str(p["text"])) for p in runtimes.preflight(self.ctx, prepare)]

    def test_stages(self):
        self.assertEqual(self.stages()[0][0], "runtime")
        self.assertIn("No runtime is selected", self.stages()[0][1])
        exe = victory_package(os.path.join(self.tmp, "pkg"))
        runtimes.remember(self.ctx, runtimes.identify(exe), "manual", activate=True)
        self.assertEqual(self.stages(), [])
        self.assertEqual([s for s, _ in self.stages(prepare=True)], ["runtime"])

        self.ctx.update_settings(game_dir="")
        self.assertEqual([s for s, _ in self.stages()], ["game"])
        self.ctx.update_settings(game_dir=os.path.join(self.tmp, "gone"))
        self.assertIn("does not exist", self.stages()[0][1])
        other = os.path.join(self.tmp, "other game")
        os.makedirs(other)
        self.ctx.update_settings(game_dir=other)
        self.assertIn("has no", self.stages()[0][1])
        make_pe(os.path.join(other, runtimes.GAME_EXE), x64=False)
        self.assertIn("not a 64-bit", self.stages()[0][1])
        self.ctx.update_settings(game_dir=self.game)

        os.remove(exe)
        problems = runtimes.preflight(self.ctx)
        self.assertEqual(problems[0]["stage"], "runtime")
        self.assertIn("gone", str(problems[0]["text"]))
        with self.assertRaises(common.ApiError) as caught:
            runtimes.launch_plan(self.ctx)
        self.assertEqual(caught.exception.status, 409)
        self.assertIn("What to do", str(caught.exception))
        self.assertEqual(self.get("preflight")["problems"][0]["stage"], "runtime")


class Scanning(Case):
    def test_scan_a_folder(self):
        base = os.path.join(self.tmp, "Мои игры")
        victory_package(os.path.join(base, "VIctory build 2"), size=MB + 100)
        victory_package(os.path.join(base, "deep", "a", "b", "fork"), name="mybuild.exe", size=MB + 100)
        leonida_checkout(os.path.join(base, "leonida src"))
        make_pe(os.path.join(base, "decoy", "victory.exe"), size=MB + 100)          # the right name, no runtime
        victory_package(os.path.join(base, "node_modules", "victory"), size=MB + 100)   # skipped folder
        result = runtimes.scan([base], drives=False, seconds=30)
        adapters = sorted(r["adapter"] for r in result["found"])
        self.assertEqual(adapters, ["leonida-script", "victory-cli", "victory-cli"])
        self.assertFalse(any("decoy" in r["path"] or "node_modules" in r["path"] for r in result["found"]))
        self.assertEqual(result["stopped"], "")
        self.assertGreater(result["looked"], 4)

    def test_scan_stops_in_time(self):
        base = os.path.join(self.tmp, "many")
        for i in range(5):
            os.makedirs(os.path.join(base, f"d{i}"))
        result = runtimes.scan([base], drives=False, seconds=-1)
        self.assertEqual(result["stopped"], "time")

    def test_the_scan_route_in_preview(self):
        answer = self.post("scan", {"where": "drives"})
        self.assertTrue(answer["preview"], "with can_run False nothing is looked for")

    def test_drive_roots(self):
        roots = runtimes.drive_roots()
        self.assertTrue(roots)
        if common.WINDOWS:
            self.assertTrue(all(len(r) == 3 and r.endswith(":\\") for r in roots))


class Ids(unittest.TestCase):
    def test_ids_ignore_case_on_windows(self):
        a = runtimes.runtime_id("victory-cli", r"C:\Games\X\victory.exe")
        self.assertEqual(len(a), 12)
        if common.WINDOWS:
            self.assertEqual(a, runtimes.runtime_id("victory-cli", r"c:\games\x\VICTORY.EXE"))
        self.assertNotEqual(a, runtimes.runtime_id("leonida-cli", r"C:\Games\X\victory.exe"))

    def test_status_rules(self):
        self.assertEqual(runtimes._status({"adapter": "victory-cli", "problems": [], "limits": []}), "supported")
        self.assertEqual(runtimes._status({"adapter": "victory-cli", "problems": [], "limits": ["x"]}), "partial")
        self.assertEqual(runtimes._status({"adapter": "victory-cli", "problems": [{}], "limits": []}), "unsupported")
        self.assertEqual(runtimes._status({"adapter": "made-up", "problems": [], "limits": []}), "unsupported")
        self.assertEqual(runtimes.inspect({"adapter": "made-up", "path": "C:\\x"})["status"], "unsupported")


class CognacPackage(Case):
    def fixture(self, brand=True, prefix=b"COGNAC"):
        root = os.path.join(self.tmp, "Cognac test package")
        adapter = runtimes.ADAPTERS["cognac-package"]
        words = CLI_WORDS + (prefix + b"_CACHE_DIR", prefix + b"_DATA_DIR")
        exe = make_pe(os.path.join(root, adapter.EXE), words=words + (adapter.BRAND,) if brand else words, size=BIG)
        write(os.path.join(root, adapter.MANIFEST), '{"format": 1, "runtime": "Cognac"}')
        write(os.path.join(root, adapter.SCRIPT), "# package starter")
        write(os.path.join(root, adapter.PRESET), "[picture]")
        return root, exe

    def test_the_package_has_its_own_play_and_prepare_commands(self):
        root, exe = self.fixture()
        record = runtimes.identify(root)[0]
        self.assertEqual(runtimes.identify(exe)[0]["id"], record["id"])
        self.assertEqual(record["adapter"], "cognac-package")
        self.assertEqual(record["kind"], "Cognac")
        self.assertFalse(record["problems"], self.problems_text(record))
        runtimes.remember(self.ctx, [record], "test", activate=True)
        play = runtimes.launch_plan(self.ctx)
        warm = runtimes.launch_plan(self.ctx, prepare=True)
        for plan in (play, warm):
            argv = plan["argv"]
            self.assertEqual(plan["cwd"], root)
            self.assertEqual(argv[argv.index("-GameDirectory") + 1], self.game)
            self.assertIn("-SeriesS", argv)
            self.assertIn("-Launcher", argv)
            self.assertIn("process-mark", plan["runtime"]["features"])
        self.assertNotIn("-WarmCache", play["argv"])
        self.assertIn("-WarmCache", warm["argv"])

    def test_recognizes_existing_cognac_packages(self):
        root, _ = self.fixture(prefix=b"LARP")
        record = runtimes.identify(root)[0]
        self.assertEqual(record["adapter"], "cognac-package")
        self.assertFalse(record["problems"], self.problems_text(record))

    def test_the_manifest_alone_does_not_accept_an_unbranded_executable(self):
        root, _exe = self.fixture(brand=False)
        record = runtimes.identify(root)[0]
        self.assertEqual(record["status"], "unsupported")
        self.assertIn("not a Cognac runtime build", self.problems_text(record))


class AnyFork(Case):
    """A runtime is what its contents say: the family comes from its settings prefix, never from its file name."""

    def limits_text(self, record: dict) -> str:
        return " ".join(str(limit) for limit in record.get("limits") or [])

    def test_an_unknown_fork_whatever_its_name(self):
        first = None
        for name in ("acme.exe", "leonida.exe", "victory.exe"):
            with self.subTest(name=name):
                exe = make_pe(os.path.join(self.tmp, "bare " + name[:-4], name), words=ACME_WORDS)
                record = runtimes.identify(exe)[0]
                self.assertEqual((record["adapter"], record["family"], record["prefix"], record["status"]),
                                 ("acme-cli", "acme", "ACME", "partial"), self.problems_text(record))
                self.assertEqual(record["kind"], "Fork ACME (executable)")
                self.assertIn("no profile", self.limits_text(record))
                if first is None:
                    first = record
                else:
                    self.assertEqual(record["limits"], first["limits"], "the same contents, the same result")

    def test_a_larp_named_file_without_the_command_line(self):
        exe = make_pe(os.path.join(self.tmp, "larp", "larp.exe"), words=(b"LARP_CACHE_DIR", b"LARP_DATA_DIR"))
        record = runtimes.identify(exe)[0]
        self.assertEqual((record["adapter"], record["status"]), ("larp-cli", "unsupported"))
        self.assertIn("does not have the runtime command line", self.problems_text(record))

    def test_a_known_profile_is_said_by_its_name(self):
        exe = make_pe(os.path.join(self.tmp, "l", "whatever.exe"), words=CLI_WORDS + (b"LARP_CACHE_DIR",))
        record = runtimes.identify(exe)[0]
        self.assertEqual((record["adapter"], record["family"], record["kind"]), ("larp-cli", "larp", "LARP (executable)"))
        self.assertNotIn("no profile", self.limits_text(record))

    def test_no_settings_prefix_is_a_named_limit(self):
        exe = make_pe(os.path.join(self.tmp, "anon", "runtime.exe"), words=CLI_WORDS)
        record = runtimes.identify(exe)[0]
        self.assertEqual((record["adapter"], record["family"], record["status"]), ("fork-cli", "fork", "partial"))
        self.assertIn("No settings names", self.limits_text(record))

    def test_the_settings_prefix(self):
        exe = make_pe(os.path.join(self.tmp, "p", "a.exe"),
                      words=(b"RUST_LOG", b"DIRACME_CACHE_DIR", b"ACME_DATA_DIR", b"ACME_LOG", b"OTHER_LOG"))
        prefix, roles = runtimes.settings_prefix(exe)
        self.assertEqual(prefix, "ACME", "a name glued to the word before it is still read")
        self.assertEqual(sorted(roles), ["CACHE_DIR", "DATA_DIR", "LOG"])
        exe = make_pe(os.path.join(self.tmp, "p", "b.exe"), words=(b"RUST_LOG", b"OTHER_LOG"))
        self.assertEqual(runtimes.settings_prefix(exe)[0], None, "a log setting alone names no family")
        self.assertEqual(runtimes.family_of_prefix("LEONIDA"), "leonida")
        self.assertEqual(runtimes.family_of_prefix("ACME"), "acme")
        self.assertEqual(runtimes.family_of_prefix(None), "fork")

    def test_helpers_and_small_programs_are_not_looked_at(self):
        folder = os.path.join(self.tmp, "helpers")
        for name in ("unins000.exe", "vc_redist.x64.exe", "crashpad_handler.exe", "DXSETUP.exe"):
            make_pe(os.path.join(folder, name), words=ACME_WORDS, size=BIG)
        make_pe(os.path.join(folder, "tiny.exe"), words=ACME_WORDS)
        make_pe(os.path.join(folder, runtimes.GAME_EXE), words=ACME_WORDS, size=BIG)
        self.assertEqual(runtimes.package_exes(folder), [])
        self.assertEqual(runtimes.identify(folder), [])
        self.assertEqual(runtimes.identify(os.path.join(folder, "tiny.exe"))[0]["adapter"], "acme-cli",
                         "an executable the user chooses is checked whatever its size")


class ForkPackages(Case):
    """A fork's package, started the way its own starter starts it (the starter is read, never run)."""

    def setUp(self):
        super().setUp()
        self.root = os.path.join(self.tmp, "ACME fork пакет 0.4")

    def limits_text(self, record: dict) -> str:
        return " ".join(str(limit) for limit in record.get("limits") or [])

    def test_found_from_its_folder_and_from_its_executable(self):
        exe = fork_package(self.root, game=self.game)
        before = tree_state(self.root)
        for path in (self.root, exe):
            with self.subTest(path=os.path.relpath(path, self.tmp)):
                records = runtimes.identify(path)
                self.assertEqual(len(records), 1)
                record = records[0]
                self.assertEqual((record["adapter"], record["path"], record["exe"], record["family"], record["prefix"]),
                                 ("fork-package", self.root, exe, "acme", "ACME"))
                self.assertEqual(record["status"], "partial", self.problems_text(record))
                self.assertEqual(record["kind"], "Fork ACME (package)")
                self.assertEqual(len(record["limits"]), 1, record["limits"])
                self.assertIn("no profile", self.limits_text(record), "the only reason it is partial")
                self.assertEqual(record["identity"]["starters"],
                                 ["series-s.cmd → bin\\launch.ps1", "series-x.cmd → bin\\launch.ps1"])
                self.assertEqual(record["identity"]["exe_rel"], os.path.join("bin", "acme.exe"))
                self.assertEqual(record["env"], fork_env(self.root), "commented lines are not settings")
                self.assertEqual(record["env_clear"], ["ACME_*"])
                self.assertEqual({c: v["how"] for c, v in record["consoles"].items()},
                                 {"series-s": "explicit", "series-x": "default"})
                mapped = " ".join(record["mapped"])
                for words in ("frame_rate = 40", "--stream-budget 1500", "-quickStart", "ACME_MODE=fast",
                              "started without -Long"):
                    self.assertIn(words, mapped)
                self.assertNotIn("-SeriesS,", mapped, "the console switch is the console choice, not a left-out one")
                self.assertEqual(record["game_dir_starter"], self.game)
                self.assertEqual(len(record["sha256"]), 64)
        self.assertEqual(tree_state(self.root), before, "nothing is written into the package")

    def test_the_launch_plan_is_what_the_starter_runs(self):
        exe = fork_package(self.root, game=self.game)
        before = tree_state(self.root)
        runtimes.remember(self.ctx, runtimes.identify(self.root), "manual", activate=True)
        with unittest.mock.patch.dict(os.environ, {"ACME_STALE": "1", "COGNAC_TEST_OTHER": "2"}):
            for console in runtimes.CONSOLES:
                with self.subTest(console=console):
                    self.ctx.modules["config"] = fake_config(console=console)
                    plan = runtimes.launch_plan(self.ctx)
                    self.assertEqual(plan["argv"], fork_argv(exe, self.game, console))
                    self.assertEqual(plan["cwd"], self.root, "Set-Location $here")
                    self.assertIn("ACME_STALE", plan["env"])
                    self.assertIsNone(plan["env"]["ACME_STALE"], "cleared, as the starter clears ACME_*")
                    self.assertNotIn("COGNAC_TEST_OTHER", plan["env"])
                    self.assertEqual({k: v for k, v in plan["env"].items() if v is not None}, fork_env(self.root))
                    self.assertEqual(plan["adapter"], "fork-package")
                    self.assertEqual(plan["starter"], ("series-s.cmd" if console == "series-s" else "series-x.cmd")
                                     + " → bin\\launch.ps1")
            with self.assertRaises(common.ApiError) as caught:
                runtimes.launch_plan(self.ctx, prepare=True)
            self.assertEqual(caught.exception.details.get("stage"), "runtime")
        # options.ini is read at each start, as the starter reads it at each launch.
        write(os.path.join(self.root, "options.ini"), "frame_rate = 60\n# nothing else\n")
        self.ctx.modules["config"] = fake_config(console="series-s")
        plan = runtimes.launch_plan(self.ctx)
        self.assertEqual(plan["argv"], fork_argv(exe, self.game, "series-s", budget=None))
        self.assertEqual(plan["env"]["ACME_FRAME_RATE"], "60")
        self.assertEqual({k: v for k, v in before.items() if k != "options.ini"},
                         {k: v for k, v in tree_state(self.root).items() if k != "options.ini"})

    def test_the_runner_starts_it_as_the_starter_does(self):
        exe = fork_package(self.root, game=self.game)
        runtimes.remember(self.ctx, runtimes.identify(self.root), "manual", activate=True)
        self.ctx.modules["runtimes"] = runtimes
        hooks = runner.Hooks(core)
        hooks.spawn = lambda *a, **k: self.fail("nothing may be spawned here")
        hooks.open_process = lambda pid: None
        supervisor = runner.Supervisor(hooks)
        supervisor.attach(self.ctx)
        answer = supervisor.play({})
        self.assertTrue(answer["preview"])
        self.assertEqual(answer["would_run"], fork_argv(exe, self.game, "series-s"))

    def test_what_is_not_there_is_named(self):
        fork_package(self.root, game=self.game, folders=False)
        record = runtimes.identify(self.root)[0]
        self.assertEqual(record["status"], "partial", self.problems_text(record))
        limits = self.limits_text(record)
        self.assertIn("creates cache\\ before the start", limits)
        self.assertIn("creates data\\ before the start", limits)
        self.assertIn("ACME_DLSS_PATH = bin\\dlss\\: that folder is not in the package", limits)
        self.assertFalse(os.path.exists(os.path.join(self.root, "cache")), "the launcher does not create it")

    def test_a_starter_that_would_stop(self):
        fork_package(self.root, game=self.game, options="frame_rate = 60\nturbo = on\n")
        record = runtimes.identify(self.root)[0]
        self.assertEqual(record["status"], "unsupported")
        self.assertIn("turbo = on", self.problems_text(record))
        self.assertIn("would stop", self.problems_text(record))

    def test_a_32_bit_build(self):
        fork_package(self.root, game=self.game, x64=False)
        record = runtimes.identify(self.root)[0]
        self.assertEqual((record["adapter"], record["status"]), ("fork-package", "unsupported"))
        self.assertIn("not a 64-bit", self.problems_text(record))

    def test_missing_dlls(self):
        exe = fork_package(self.root, game=self.game, imports=("KERNEL32.dll", "acme_test_missing.dll"))
        record = runtimes.identify(self.root)[0]
        self.assertEqual(record["status"], "unsupported")
        self.assertIn("acme_test_missing.dll", self.problems_text(record))
        make_pe(os.path.join(os.path.dirname(exe), "acme_test_missing.dll"))
        self.assertEqual(runtimes.inspect(record)["status"], "partial", "the DLL beside it is found")

    def test_the_executable_gone(self):
        exe = fork_package(self.root, game=self.game)
        runtimes.remember(self.ctx, runtimes.identify(self.root), "manual", activate=True)
        os.remove(exe)
        answer = self.post("recheck", {})
        record = answer["runtimes"][0]
        self.assertEqual(record["status"], "unsupported")
        self.assertIn("gone", " ".join(str(p["text"]) for p in record["problems"]))
        with self.assertRaises(common.ApiError) as caught:
            runtimes.launch_plan(self.ctx)
        self.assertEqual(caught.exception.status, 409)

    def test_its_game_folder_is_another_one(self):
        theirs = "E:\\Other Games\\GTA copy"
        exe = fork_package(self.root, game=theirs)
        runtimes.remember(self.ctx, runtimes.identify(self.root), "manual", activate=True)
        notes = runtimes.preflight_notes(self.ctx)
        self.assertEqual(len(notes), 1)
        self.assertIn(theirs, str(notes[0]["text"]))
        self.assertIn("game-dir.txt", str(notes[0]["text"]))
        self.assertEqual(self.get("preflight")["problems"], [], "it does not stop a start")
        plan = runtimes.launch_plan(self.ctx)
        self.assertEqual(plan["argv"], fork_argv(exe, self.game, "series-s"), "the launcher's game folder is passed")
        self.assertTrue(any(theirs in note for note in plan["notes"]))
        with open(os.path.join(self.root, "game-dir.txt"), encoding="utf-8") as f:
            self.assertEqual(f.read().strip(), theirs, "the file is left as it is")

    def test_a_package_never_configured(self):
        """No game-dir.txt yet (the package's configure step writes it) and a starter that stops without it: the
        launcher's own game folder stands in for it, and the package is found from its executable."""
        exe = fork_package(self.root, game=None)
        launch = FORK_LAUNCH.replace(
            "$gameDir = (Get-Content (Join-Path $here 'game-dir.txt') -TotalCount 1).Trim()",
            "$gameFile = Join-Path $here 'game-dir.txt'\n"
            "if (-not (Test-Path $gameFile)) { throw 'no game-dir.txt: run configure.cmd first' }\n"
            "$gameDir = (Get-Content $gameFile -TotalCount 1).Trim()")
        self.assertNotEqual(launch, FORK_LAUNCH)
        write(os.path.join(self.root, "bin", "launch.ps1"), launch)
        before = tree_state(self.root)
        record = runtimes.identify(exe)[0]
        self.assertEqual((record["adapter"], record["path"], record["exe"]), ("fork-package", self.root, exe),
                         self.problems_text(record))
        self.assertEqual(record["status"], "partial", self.problems_text(record))
        self.assertEqual(len(record["limits"]), 1, record["limits"])
        self.assertIn("game-dir.txt is not there yet", " ".join(record["mapped"]))
        self.assertIsNone(record["game_dir_starter"])
        runtimes.remember(self.ctx, [record], "manual", activate=True)
        self.assertEqual(runtimes.preflight_notes(self.ctx), [], "no folder of its own to differ from the launcher's")
        for console in runtimes.CONSOLES:
            with self.subTest(console=console):
                self.ctx.modules["config"] = fake_config(console=console)
                self.assertEqual(runtimes.launch_plan(self.ctx)["argv"], fork_argv(exe, self.game, console))
        self.assertEqual(tree_state(self.root), before, "nothing is written into the package")
        self.assertFalse(os.path.exists(os.path.join(self.root, "game-dir.txt")))

    def test_one_starter_and_a_console_switch(self):
        """Only series-s.cmd at the top, calling bin\\launch.ps1 -SeriesS: Xbox Series X is that script without the
        switch, as the package's series-x.cmd would start it."""
        exe = fork_package(self.root, game=self.game)
        os.remove(os.path.join(self.root, "series-x.cmd"))
        record = runtimes.identify(self.root)[0]
        self.assertEqual({c: v["how"] for c, v in record["consoles"].items()},
                         {"series-s": "explicit", "series-x": "switch"})
        self.assertEqual(len(record["limits"]), 1, record["limits"])
        self.assertIn("no profile", self.limits_text(record), "the console choice reaches it")
        self.assertIn("without -SeriesS", " ".join(record["mapped"]))
        runtimes.remember(self.ctx, [record], "manual", activate=True)
        for console in runtimes.CONSOLES:
            with self.subTest(console=console):
                self.ctx.modules["config"] = fake_config(console=console)
                plan = runtimes.launch_plan(self.ctx)
                self.assertEqual(plan["argv"], fork_argv(exe, self.game, console))
                self.assertEqual({k: v for k, v in plan["env"].items() if v is not None}, fork_env(self.root))
                self.assertEqual("without -SeriesS" in plan["starter"], console == "series-x", plan["starter"])

    def test_found_from_the_folder_it_was_extracted_into(self):
        outer = os.path.join(self.tmp, "Downloads", "ACME 0.4")
        self.root = os.path.join(outer, "Acme")
        exe = fork_package(self.root, game=self.game)
        os.makedirs(os.path.join(outer, "Game"))
        self.assertEqual(runtimes.identify(outer), [], "identify() reads the folder's own layout only")
        records = runtimes.identify_folder_or_below(outer)
        self.assertEqual([(r["adapter"], r["path"], r["exe"]) for r in records], [("fork-package", self.root, exe)])
        self.ctx.pick_folder = lambda *a, **k: outer
        answer = self.post("add", {"kind": "folder"})
        self.assertEqual(answer["added"], [runtimes.runtime_id("fork-package", self.root)])

    def test_a_cmd_starter_reading_its_game_folder_file(self):
        root = os.path.join(self.tmp, "cmd fork set p")
        exe = make_pe(os.path.join(root, "acme.exe"), words=ACME_WORDS, size=BIG)
        write(os.path.join(root, "Play.cmd"),
              "@echo off\n"
              "if not exist \"%~dp0game-dir.txt\" (\n"
              "  echo run setup.cmd first\n"
              "  exit /b 2\n"
              ")\n"
              "set /p GAME=<\"%~dp0game-dir.txt\"\n"
              "\"%~dp0acme.exe\" run \"%GAME%\\game_scarlett_master.exe\" --console series-s --execute\n")
        for theirs in (None, "E:\\Their Game"):
            with self.subTest(theirs=theirs):
                if theirs is not None:
                    write(os.path.join(root, "game-dir.txt"), theirs + "\n")
                record = runtimes.identify(root)[0]
                self.assertEqual((record["adapter"], record["exe"]), ("fork-package", exe), self.problems_text(record))
                self.assertEqual(record["game_dir_starter"], theirs)
                self.assertNotIn("set /p", self.limits_text(record), "the line is followed, not named")
                runtimes.remember(self.ctx, [record], "manual", activate=True)
                self.ctx.modules["config"] = fake_config(console="series-s")
                self.assertEqual(runtimes.launch_plan(self.ctx)["argv"],
                                 [exe, "run", os.path.join(self.game, runtimes.GAME_EXE), "--console", "series-s",
                                  "--execute"])

    def test_switches_declared_first_in_param(self):
        params = next(n.a for n in starters.Parser("param([switch]$Intro, [switch]$SeriesS, [string]$Game = 'x')\n")
                      .script() if n.kind == "param")
        self.assertEqual([(name, switch) for name, switch, _ in params],
                         [("Intro", True), ("SeriesS", True), ("Game", False)])
        for code in ("$a[b]", "($a)[b]", "$a.b[c]"):
            self.assertNotIn("type", [t.kind for t in starters.tokenize(code)], code)
        self.assertIn("type", [t.kind for t in starters.tokenize("$x = ([int]$y)")])

    def test_a_cmd_starter_with_set_lines(self):
        root = os.path.join(self.tmp, "cmd fork")
        exe = make_pe(os.path.join(root, "bin", "acme.exe"), words=ACME_WORDS, size=BIG)
        os.makedirs(os.path.join(root, "cache"))
        write(os.path.join(root, "Play ACME.cmd"),
              "@echo off\n"
              "rem set \"ACME_OFF=1\"\n"
              ":: set \"ACME_OFF2=1\"\n"
              "set \"ACME_CACHE_DIR=%~dp0cache\"\n"
              "set \"ACME_LEVEL=3\"\n"
              "set ACME_GAME_DIR=" + self.game + "\n"
              "for /f %%i in (level.txt) do set \"ACME_FROM_FILE=%%i\"\n"
              "cd /d \"%~dp0\"\n"
              "\"%~dp0bin\\acme.exe\" run \"%ACME_GAME_DIR%\\game_scarlett_master.exe\" --console=series-x --execute -- -fast\n")
        record = runtimes.identify(root)[0]
        self.assertEqual((record["adapter"], record["family"]), ("fork-package", "acme"), self.problems_text(record))
        self.assertEqual(record["env"]["ACME_CACHE_DIR"].rstrip("\\"), os.path.join(root, "cache"))
        self.assertEqual(record["env"]["ACME_LEVEL"], "3")
        self.assertNotIn("ACME_OFF", record["env"])
        self.assertNotIn("ACME_OFF2", record["env"])
        limits = self.limits_text(record)
        self.assertIn("for /f", limits, "a line the reader does not follow is named")
        self.assertIn("No starter of the package starts it as Xbox Series S", limits)
        runtimes.remember(self.ctx, [record], "manual", activate=True)
        self.ctx.modules["config"] = fake_config(console="series-x")
        plan = runtimes.launch_plan(self.ctx)
        self.assertEqual(plan["argv"], [exe, "run", os.path.join(self.game, runtimes.GAME_EXE), "--console=series-x",
                                        "--execute", "--", "-fast"], "its own spelling of the switches is kept")

    def test_scan_finds_packages(self):
        base = os.path.join(self.tmp, "Сборки")
        fork_package(os.path.join(base, "ACME 0.4"), game=self.game)
        fork_package(os.path.join(base, "x", "y", "deep pkg"), game=self.game)
        make_pe(os.path.join(base, "tools", "unins000.exe"), words=ACME_WORDS, size=BIG)
        make_pe(os.path.join(base, "small", "acme.exe"), words=ACME_WORDS)
        result = runtimes.scan([base], drives=False, seconds=30)
        found = sorted((r["adapter"], os.path.relpath(r["path"], base)) for r in result["found"])
        self.assertEqual(found, [("fork-package", "ACME 0.4"), ("fork-package", os.path.join("x", "y", "deep pkg"))])
        self.assertEqual(result["stopped"], "")

    def test_drive_scan_hints(self):
        fork_package(self.root, game=self.game)
        self.assertTrue(starters.mentions_execute(self.root), "its starter calls a script that runs --execute")
        other = os.path.join(self.tmp, "tools")
        write(os.path.join(other, "go.cmd"), "@echo off\nnotepad.exe readme.txt\n")
        self.assertFalse(starters.mentions_execute(other))
        for name in ("LARP v1.2.1", "Fork of something", "VIctory"):
            self.assertTrue(runtimes._wanted(name), name)
        self.assertFalse(runtimes._wanted("Photos"))

    def test_records_of_older_checks_are_identified_again(self):
        exe = fork_package(self.root, game=self.game)
        vic = victory_package(os.path.join(self.tmp, "VIctory old"))
        old_id = runtimes.runtime_id("victory-cli", exe)
        vic_id = runtimes.runtime_id("victory-cli", vic)
        stored = {"format": 1, "active": old_id, "runtimes": {
            old_id: {"id": old_id, "adapter": "victory-cli", "path": exe, "status": "partial", "label": "VIctory",
                     "language": "en/2", "problems": [], "limits": ["an old text"], "source": "manual", "added": 1.0},
            vic_id: {"id": vic_id, "adapter": "victory-cli", "path": vic, "status": "partial", "label": "VIctory",
                     "language": "en/2", "problems": [], "limits": [], "source": "scan", "added": 2.0}}}
        os.makedirs(self.ctx.settings_dir, exist_ok=True)
        with open(os.path.join(self.ctx.settings_dir, "runtimes.json"), "w", encoding="utf-8") as f:
            json.dump(stored, f)
        listing = self.get("list")
        by_adapter = {r["adapter"]: r for r in listing["runtimes"]}
        self.assertEqual(sorted(by_adapter), ["fork-package", "victory-cli"])
        fork = by_adapter["fork-package"]
        self.assertEqual((fork["path"], fork["exe"]), (self.root, exe))
        self.assertTrue(fork["active"], "the active runtime stays the active one under its new id")
        self.assertEqual(listing["active"], runtimes.runtime_id("fork-package", self.root))
        self.assertEqual(fork["source"], "manual")
        self.assertEqual(by_adapter["victory-cli"]["id"], vic_id, "a VIctory release keeps its kind and id")
        data = runtimes.load(self.ctx)
        self.assertEqual({r["checks"] for r in data["runtimes"].values()}, {runtimes.CHECKS})


class StarterReading(unittest.TestCase):
    """The static reader of starters (backend/starters.py): Windows command lines and PowerShell, never run."""

    def test_command_lines(self):
        split = starters.split_command_line
        self.assertEqual(split('run "C:\\a b\\x.exe" --execute'), ["run", "C:\\a b\\x.exe", "--execute"])
        self.assertEqual(split('a "b\\"c" d'), ["a", 'b"c', "d"])
        self.assertEqual(split('"C:\\dir\\\\" x'), ["C:\\dir\\", "x"])
        self.assertEqual(split("  one   two  "), ["one", "two"])

    def test_a_script_is_read_not_run(self):
        tmp = tempfile.mkdtemp(prefix="cognac starters ")
        self.addCleanup(shutil.rmtree, tmp, True)
        exe = make_pe(os.path.join(tmp, "bin", "acme.exe"), words=ACME_WORDS, size=BIG)
        marker = os.path.join(tmp, "ran.txt")
        write(os.path.join(tmp, "go.cmd"), '@echo off\npowershell -NoProfile -File "%~dp0bin\\go.ps1"\n')
        write(os.path.join(tmp, "bin", "go.ps1"),
              "$root = Split-Path -Parent $PSScriptRoot\n"
              "Set-Content -Path (Join-Path $root 'ran.txt') -Value 'ran'\n"
              "$env:ACME_CACHE_DIR = Join-Path $env:LOCALAPPDATA 'acme'\n"
              "$env:ACME_DATA_DIR = (Get-Random).ToString()\n"
              "& (Join-Path $PSScriptRoot 'acme.exe') run 'D:\\G\\game_scarlett_master.exe' --execute\n")
        result = starters.read_starter(tmp, os.path.join(tmp, "go.cmd"), exe, "ACME")
        self.assertTrue(result["runs"])
        self.assertEqual(result["chain"], ["go.cmd", "bin\\go.ps1"])
        self.assertEqual(result["args"], ["run", "D:\\G\\game_scarlett_master.exe", "--execute"])
        self.assertEqual(result["env"]["ACME_CACHE_DIR"], os.path.join(os.environ["LOCALAPPDATA"], "acme"))
        self.assertTrue(starters.is_unknown(result["env"]["ACME_DATA_DIR"]), "a value it cannot know is not guessed")
        self.assertFalse(os.path.exists(marker), "nothing was run")


def _real_entries() -> list[tuple[str, str, str]]:
    out = []
    for item in os.environ.get("COGNAC_TEST_RUNTIMES", "").split(";"):
        if "=>" not in item:
            continue
        path, expect = item.split("=>", 1)
        adapter, _, status = expect.partition(":")
        out.append((path.strip(), adapter.strip(), status.strip() or "*"))
    return out


class RealBuilds(unittest.TestCase):
    """Runtime builds of this PC, named by COGNAC_TEST_RUNTIMES; only read, never run."""

    def test_named_builds(self):
        entries = _real_entries()
        if not entries:
            self.skipTest("COGNAC_TEST_RUNTIMES is not set")
        for path, adapter, status in entries:
            with self.subTest(path=os.path.basename(path.rstrip("\\/"))):
                if not os.path.exists(path):
                    self.skipTest("not on this PC")
                records = runtimes.identify(path)
                self.assertTrue(records, "found")
                record = records[0]
                self.assertEqual(record["adapter"], adapter)
                if status != "*":
                    self.assertEqual(record["status"], status,
                                     " ".join(str(p["text"]) for p in record.get("problems") or []))
                self.assertIn(record["status"], runtimes.STATUSES)
                self.assertTrue(record["label"])
                if record["status"] != "unsupported":
                    self.assertTrue(record.get("sha256"), "a build that can start is identified by its hash")
                if record["status"] == "partial":
                    self.assertTrue(record["limits"], "partial only with each reason named")
                if record["status"] == "supported":
                    self.assertEqual(record["limits"], [])
                if record["adapter"] == "fork-package" and record["status"] != "unsupported":
                    self.check_package(record)

    def check_package(self, record: dict):
        """A real package: its starter is mapped for each console, and the launch plan is the one its starter runs
        (the executable, --execute, the package's folder), with the game folder its game-dir.txt names when that
        folder is on this PC. Nothing is started."""
        self.assertTrue(os.path.isfile(record["exe"]))
        self.assertTrue(record["consoles"], "a starter of the package is followed")
        build_sha = (record.get("identity") or {}).get("build_sha256")
        if build_sha:
            self.assertEqual(build_sha, record["sha256"], "the executable is the one BUILD.txt describes")
        game = record.get("game_dir_starter")
        if not game or not os.path.isfile(os.path.join(game, runtimes.GAME_EXE)):
            return
        tmp = tempfile.mkdtemp(prefix="cognac real ")
        self.addCleanup(shutil.rmtree, tmp, True)
        ctx = common.Context(repo=tmp, settings_dir=os.path.join(tmp, "settings"), can_run=False, core=core)
        ctx.update_settings(game_dir=game)
        runtimes.remember(ctx, [record], "manual", activate=True)
        for console in record["consoles"]:
            ctx.modules["config"] = fake_config(console=console)
            plan = runtimes.launch_plan(ctx)
            self.assertEqual(plan["argv"][0], record["exe"])
            self.assertEqual(plan["argv"][1:3], ["run", os.path.join(game, runtimes.GAME_EXE)])
            self.assertIn("--execute", plan["argv"])
            self.assertEqual(plan["cwd"], record["path"])
            self.assertEqual(runtimes.preflight_notes(ctx), [], "its game-dir.txt names the folder used")

    def test_the_launchers_own_checkout(self):
        if not os.path.isfile(os.path.join(REPO, "scripts", "play-d3d12.ps1")):
            self.skipTest("this launcher is not in a Leonida checkout")
        record = runtimes.identify(REPO)[0]
        self.assertEqual(record["adapter"], "leonida-script")
        self.assertIn(record["status"], runtimes.STATUSES)
        self.assertTrue(record["version"])


if __name__ == "__main__":
    unittest.main(verbosity=1)
