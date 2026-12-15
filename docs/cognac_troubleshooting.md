# Cognac Launcher: troubleshooting

When a start fails, the Play page names the **stage** (runtime, game, data folder, dependencies, start), the exact
error (with the program's exit code and the last lines of its output) and what to do. The table below lists the
usual causes.

## The launcher does not open

| What you see | Cause and fix |
| --- | --- |
| A window "Cognac could not start the launcher" with an error text | The text is the launcher's own error. The full output is in `logs\launcher-start.log` in the launcher folder (or `%LOCALAPPDATA%\Cognac\logs` when that folder is read-only). |
| "The bundled Python is missing" | The package was extracted only partly, or an antivirus removed files. Extract the whole zip again. |
| Windows protected your PC (SmartScreen) | The program is not code-signed: **More info → Run anyway**, or right-click the zip → Properties → Unblock before extracting. |
| Nothing happens, no window | The launcher may already be running: its window opens again on a second start. Otherwise run `CognacLauncher.bat` to see its console. |
| "Microsoft Edge WebView2 Runtime could not be used" | The window needs Microsoft Edge WebView2. Install the Evergreen runtime from Microsoft, or take the offered way through your browser: everything works the same there. |
| The page opens in a normal browser tab | You started `CognacLauncher.bat`, or took the browser way above, and neither Edge nor Chrome was found for an app window. Everything works the same. |

## The game does not start

| What the launcher says | Cause and fix |
| --- | --- |
| Cannot start (runtime): No runtime is selected | **Settings → Runtime**: add a runtime. See [cognac_runtimes.md](cognac_runtimes.md). |
| Cannot start (runtime): … with a problem and "What to do" | The active runtime fails a check (moved, deleted, a DLL missing…). Do what it says, or choose another runtime. |
| Cannot start (game): The game folder is not selected / has no game_scarlett_master.exe | **Settings → Folders**: choose the folder of your copy that holds `game_scarlett_master.exe`. |
| Cannot start (game): … is not a 64-bit Windows executable | The file in the game folder is not the game's executable (damaged or replaced). Use an unmodified copy. |
| Drive X: has N GB free — less than 1 GB | The data folder's drive is full. Free space, or **Settings → Folders → Data folder** on another drive. |
| Could not start the runtime: its folder does not exist (WinError 267) | The runtime was moved or its drive is not connected. **Settings → Runtime → Check again**, or add it again from its new place. |
| Could not start the runtime: … was not found / access … was denied | The file is gone, or an antivirus blocks it. Restore or allow it. |
| PowerShell could not open the launch script (0xFFFD0000) | The runtime's `scripts\play-d3d12.ps1` is missing: the runtime folder is incomplete. Choose the runtime again. |
| A DLL the runtime needs is missing (0xC0000135) | Install the Microsoft Visual C++ Redistributable (x64), or put the runtime package's DLLs next to its `.exe`. |
| The runtime or one of its DLLs is not a 64-bit program (0xC000007B) | A 32-bit DLL is next to the runtime. Use the runtime package's own DLLs. |
| This runtime cannot prepare shaders ahead | Only a Leonida runtime with its launch script prepares shaders before the game; the others build them while it runs. |

## Reporting a problem

**Tools → Diagnostics report** builds a text to copy into a bug report: the launcher's version and mode, the active
runtime (kind, status, version, build, commit, the start of its SHA-256, its problems), the PC (processor, graphics
card and driver, memory, drives), the launch command and the last launches. Paths are written as `<game folder>`,
`<data folder>`, `<runtime folder>`, `~` for your user folder, and your user name is replaced by `<user>`. Nothing
is sent anywhere: you copy it yourself.

## Starting by hand

```powershell
.\python\python.exe -I .\launcher\cognac\server.py
.\python\python.exe -I .\launcher\cognac\server.py --runtime "D:\Games\Leonida"
.\python\python.exe -I .\launcher\cognac\server.py --no-run --no-window --port 8791
```

The last one is a preview: it starts nothing (no game, no script, no dialog) and prints the address to open.
