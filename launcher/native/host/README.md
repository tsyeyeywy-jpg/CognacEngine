# CognacLauncher.exe: the native window

`CognacLauncher.cpp` is a small C++20 program (Win32 + WebView2). It gives the Cognac Launcher a window of its own
and removes the local web server from the way the launcher is normally started:

| | before (`Cognac.exe` starter, `CognacLauncher.bat`) | now (`CognacLauncher.exe`) |
|---|---|---|
| window | Edge or Chrome in app mode, else the default browser | its own window with the Cognac icon |
| page and API | HTTP on `127.0.0.1:<port>` | two anonymous pipes to the backend, no port |
| console | hidden by the starter | none |
| backend | `launcher/cognac/server.py` | `launcher/cognac/pipe.py`, the same request handlers |

The page is the same `launcher/cognac/web`; none of its code knows which way it was started. The window answers the
page's requests to `https://cognac.app/…` (a name that exists only inside the window, intercepted before any
network code) by handing them to the backend over the pipe, and feeds the page's `EventSource` from frames. What it
passes on is checked: GET or POST, a path of printable ASCII up to 4096 bytes, a body up to 64 KiB; `pipe.py` checks
again. Links to other sites open in the user's browser.

`CognacLauncher.bat` still starts the HTTP way: it is the fallback for a PC without the WebView2 Runtime (Windows 10
without Edge updates) and what the tests of `server.py` cover.

## The hardware probe

    CognacLauncher.exe --probe [--no-d3d12]         prints what this PC can do, one JSON object
    CognacLauncher.exe --probe-selftest             checks the parts of the probe that call nothing, on made-up values

With one of these as its first argument the program opens no window and starts no backend. It asks Windows and the
graphics driver (DXGI, Direct3D 12, NVML, the screens, the drives' buses, a battery, the processor's instruction
sets), prints the answer as UTF-8 to standard output and ends. It changes nothing, and it neither looks at nor prints
a drive's serial number. `probe.cpp` is the C++ port of `launcher/cognac/backend/gpu_probe.py` and answers with the
same keys, types, order and values; `probe.h` names its parts, `json.h` writes the JSON.

The window puts its own path into the backend's environment as `COGNAC_NATIVE_HOST`, and `backend/hardware.py` runs
the probe from there in a process of its own, so a driver that crashes or hangs takes only that process down. Exit
codes: 0 the whole answer was printed, 1 nobody read it, 258 it did not finish within 30 seconds and ended itself;
anything else is a library that crashed the process.

The program has no console, so to read the answer by hand pass it on: `CognacLauncher.exe --probe | more` in cmd,
`& .\CognacLauncher.exe --probe | Out-String` in PowerShell.

## Build

    powershell -NoProfile -ExecutionPolicy Bypass -File launcher\native\host\build.ps1 -Nupkg <Microsoft.Web.WebView2 .nupkg> -Version 1.4.0

or with CMake (`CMakeLists.txt`). The WebView2 SDK is Microsoft's NuGet package `Microsoft.Web.WebView2`; the
version and SHA-256 the build was checked with are in `build.ps1`. Its loader is linked statically, the C runtime
too: the result is one file.

## Check

    python -I tests\test_cognac_pipe.py                         (the channel, no window)
    set COGNAC_TEST_NATIVE_HOST=<path>\CognacLauncher.exe
    python -I tests\test_cognac_native_host.py                  (opens the window in preview mode, checks that
                                                                 nothing in its process tree listens, closes it)
    python -I tests\test_cognac_native_probe.py                 (asks the C++ and the Python probe on this PC and
                                                                 compares the answers; opens the window for a moment)

## Still Python

The window and the hardware probe are native; the launcher's logic (settings, what the hardware means, components,
updates, mods, saves, starting the game) is still the Python backend it talks to. Porting that is tracked in
`docs/cpp-port.md`.
