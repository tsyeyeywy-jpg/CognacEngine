# C++ port: status and plan

Requested: both products in C++20 — `CognacLauncher.exe` as a native launcher and `Cognac.exe` as a runtime built
from C++ sources with CMake/MSVC, no Cargo. This page records what exists, what does not, and the order in which the
rest can be moved with a working build at every step. It is kept truthful: a row is "done" only when the C++ code is
in the tree and its test passes.

Sizes below were counted on 2026-12-15 (lines of source, tests included).

## Launcher

| Part | Today | C++ | Test | Still depends on |
|---|---|---|---|---|
| Window, icon, single instance, no console | `launcher/native/host/CognacLauncher.cpp` (C++20, Win32 + WebView2) | **done** | `tests/test_cognac_native_host.py` (opens the window in preview mode) | WebView2 Runtime (part of Windows 11) |
| Channel page ↔ backend without a port | `CognacLauncher.cpp` + `launcher/cognac/pipe.py` | **done** (window side) | `tests/test_cognac_pipe.py` | Python backend |
| Page (15 000 lines of JS, CSS, SVG) | `launcher/cognac/web` | kept as is: shown by the window | page tests of `test_cognac_server.py` | — |
| Hardware probe: DXGI, Direct3D 12, NVML, screens, drives, power, processor features (`gpu_probe.py`, 564 lines) | `CognacLauncher.exe --probe`: `probe.cpp`, `probe.h`, `json.h` in `launcher/native/host` (C++20), a process of its own | **done** | `tests/test_cognac_native_probe.py` (asks both probes on the PC it runs on, compares the answers key by key) | Python: `hardware.py` starts it, goes back to `gpu_probe.py` when it fails, and does everything with the answer (what it means, the recommendations, the routes) |
| Hardware facts, their meaning, recommendations, live readings (`hardware.py`, `machine.py`, 2 940 lines) | Python | not started | `test_cognac_hardware.py`, `test_cognac_machine.py` | Python |
| Settings, profiles, tuning (`config.py`, `features.py`, 2 350 lines) | Python | not started | `test_cognac_config.py` | Python |
| Runtimes and starting the game (`runtimes.py`, `runner.py`, `starters.py`, 5 870 lines) | Python + `bin\launch.ps1` | not started | `test_cognac_runtimes.py`, `test_cognac_runner.py` | Python, PowerShell |
| Components and installer (`components.py`, `install.py`, `maintenance.py`, 3 430 lines) | Python | not started | `test_cognac_components.py`, `test_cognac_install.py`, `test_cognac_maintenance.py` | Python |
| Updates and signatures (`updates.py`, `update_worker.py`, `ed25519.py`, 1 950 lines) | Python | not started | `test_cognac_updates.py` | Python |
| Mods, saves, library, shaders, controls, appearance (8 400 lines) | Python | not started | their `test_cognac_*.py` | Python |

The launcher's logic is 27 700 lines of Python with 650 tests. The order that keeps it working at every step: one
backend module at a time is rewritten as a C++ library linked into `CognacLauncher.exe`, the window answers that
module's `/api/<module>/…` requests itself and passes the rest on to the pipe as now; the module's Python tests are
re-pointed at the C++ answers before the Python file is deleted. When the last module is moved the pipe and the
bundled Python go.

The hardware probe went first and did not need that mechanism: it was a program of its own already, so the backend now
starts the C++ one instead. `gpu_probe.py` stays as the fallback and as what the test compares with. The natural next
module is `machine.py`: what the probe's answer means for the launcher. Apart from reading the head of the runtime's
log it consists of functions that call nothing, and its tests run on made-up PCs. After it come the facts `hardware.py`
reads from the registry and from Windows through ctypes; with both the window can answer `/api/hardware/…` itself, the
first module to leave the pipe. They need a JSON reader, which the C++ side does not have yet: `json.h` only writes.

## Runtime

| Crate | Lines of Rust | What it is | C++ |
|---|---:|---|---|
| `larp-gpu` | 162 000 | D3D12 command translation, queues, descriptors, PSO cache, streaming, DLSS/FSR/XeSS, frame generation, overlay | not started |
| `larp-shader` | 61 000 | shader translation to DXIL | not started |
| `larp-hle` | 56 000 | system services of the title: input, storage, audio, saves, settings | not started |
| `apps/larp` | 19 000 | `Cognac.exe`: command line, profiles, logs, hooks | not started |
| `larp-game`, `larp-formats`, `larp-loader`, `larp-core`, `larp-pe`, `larp-pipeline`, `larp-tracy` | 28 500 | game settings, file formats, loader, shared types | not started |

327 000 lines with 1 740 unit tests. Nothing of it is ported, and porting it is not a step of this release:

- **It buys no frame time.** Rust and C++ both compile to native code; the measured frame is limited by the GPU work
  of the title's own shaders (61 of 64 ms at 1712×960 → 2560×1440 on the reference RTX 3060). A rewrite changes none
  of that work.
- **It cannot be checked without the game.** The only proof of a correct port of a D3D12 translation layer is the
  title running the same route with the same picture; every module would need that run.
- **It invalidates the caches.** The translated-shader cache hashes the translator's sources verbatim
  (`runtime-src/.gitattributes`); a C++ translator is a different hash and means a full shader and pipeline rebuild
  for every user.

If the port is still wanted, the order with a buildable, testable product at every step is: leaf crates first behind
a C ABI (`larp-core`, `larp-pe`, `larp-formats`, `larp-loader`: 18 600 lines), each linked into the Rust build and
compared against the Rust original by its existing tests; then `larp-shader` with a byte-for-byte comparison of the
DXIL of every shader in a user's cache; then `larp-hle`, `larp-gpu` and the executable, each gated by a route replay
on the reference machine (FPS, 1 % low, p95/p99, VRAM, picture). A mixed C++/Rust executable is the normal state for
most of that road; the last step removes Cargo.

## What was done instead for this release

Fixes were made in the Rust runtime where measurements pointed (pipeline first-bind waits, streaming work on the
submit thread, diagnostics), and the launcher got its native window. See `CHANGELOG.md`.
