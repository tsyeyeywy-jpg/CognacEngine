# The Cognac Launcher

The launcher of the Cognac runtime: pages in a window of its own, with a navigation rail on the left (Играть,
Графика, Подбор настроек, Управление, Моды, Сохранения, Мониторинг, Инструменты, Хранилище, Настройки, О лаунчере). Its interface is English by default, with Russian to
choose in Settings; this page, the code and its comments are English. It is an unofficial, independent project: not made, endorsed or supported by the game's
publisher, and it contains none of the game. It runs your own copy of the Xbox Series build through the Leonida
Continued runtime (`d3d12/`), started by `scripts/play-d3d12.ps1`.

The brand is COGNAC, with its own drawings (`launcher/cognac/web/img`: emblem, wordmark, banner, icon, made for
this project; `tools/make_icon.py` draws the `.ico`). There is no logo, key art or font of the game's publisher, of
Xbox, NVIDIA or AMD anywhere in it. The game's name appears as plain text only.

## What goes online

No account, no cloud, no telemetry, no game download. The launcher asks GitHub for new releases of CognacEngine (the
check can be turned off in Settings), and it downloads an update or a component only after you press the button for
it: the component packages come from their publishers' own pages, with their size and SHA-256 fixed in
`launcher/cognac/backend/components.json`. Its pages load nothing from another site (the Content-Security-Policy
below forbids it).

## Starting it

- In the portable package: double-click `CognacLauncher.exe`, the native window (`launcher/native/host`, C++20 and
  WebView2). It starts the bundled Python as `server.py --stdio` and talks to it over private anonymous pipes; the
  page's requests are answered inside the window's process, so nothing listens on a port and `127.0.0.1` is not
  used. When WebView2 is missing it says so and offers the browser way below.
- From the source, or when the window does not open: double-click `CognacLauncher.bat`. It finds Python 3.12 or newer (as `Launcher.bat`
  does) and runs the server, which opens the page in an app window (Edge, else Chrome, in `--app` mode with a profile
  of its own in `%LOCALAPPDATA%\Leonida\cognac-webview`; else the default browser). Closing the window ends the
  server after 12 seconds unless a game or a job runs; a game started from it is never ended by that. When the
  launcher ends any other way (Ctrl+C, Ctrl+Break, its console window closed), its running jobs are cancelled with
  the commands they run, and the nvidia-smi sampler stops; both kinds of helper process are also in a Windows job
  object that Windows ends with the launcher's process, however it ends. The game is never in it.
- Or by hand: `python -I launcher\cognac\server.py [options]`:

| Option | What it does |
| --- | --- |
| `--port N` | serve on that port of 127.0.0.1 (default: any free one) |
| `--no-window` | print the address, open no window, never end by itself |
| `--no-run` | preview: nothing is ever started (no game, no script, no dialog, no Explorer); handlers answer what they would run |
| `--stay` | keep serving after the window closed |
| `--settings-dir DIR` | a settings folder of its own (tests): `launcher.json` lives there and starts with a data and a mods folder inside it, so nothing of yours is touched |
| `--runtime PATH` | a runtime to add and make active: a Leonida package or checkout, a fork's package (LARP or any other), a VIctory checkout, or a runtime `.exe` (alias `--repo`; see [Runtimes](#runtimes)) |

Without `--port`, `--no-window`, `--no-run` and `--settings-dir`, a second start opens the window of the launcher
that already runs instead of starting another (`%LOCALAPPDATA%\Leonida\cognac-launcher.json`).

Standard library only (Python 3.12+, `python -I`), plain ES modules and CSS with no build step and no framework.

## Runtimes

The launcher ships no runtime of its own. A **runtime** is what starts the game: a build of Leonida, VIctory, LARP or
any other fork of the VIctory family. `backend\runtimes.py` finds, identifies, checks and remembers them
(`backend\starters.py` reads a package's starters without running them), and the Settings page's
first section, «Runtime», lists them (`web\js\pages\runtimes-section.js`). One is active; the next start goes
through it. Switching is one click and needs no reinstall.

**Architectures (adapters).** Each kind of runtime has an adapter that detects it, identifies its build, checks it
and builds its launch command:

| Adapter | What it is | Started as | Launcher features |
| --- | --- | --- | --- |
| `leonida-script` | a Leonida package or checkout: `scripts\play-d3d12.ps1` and `d3d12\target\{play,diag,release}\leonida.exe` | Windows PowerShell (full path, never from PATH) `-File play-d3d12.ps1` with the Graphics page's switches | all: graphics settings, shader preparation, live status, presets |
| `victory-script` | a VIctory checkout: `scripts\play.ps1` and `target\{diag,release}\victory.exe` | PowerShell 7 `-File play.ps1 -Exe <game exe> -Console <console>` | the script picks its own settings |
| `fork-package` | a package of any VIctory-family runtime (LARP, a fork never seen, a known family in a layout of its own): its executable at the top, in `bin\` or `target\{release,diag,play}\` (two folders down at most), run with `--execute` by a `.cmd`/`.bat` at its top (directly or through the PowerShell script it calls) | exactly as that starter starts it, for the console asked (see below): its argv, its settings, the settings it clears (`env` value `None`), its folder | its own settings |
| `victory-cli` | a VIctory release: `victory*.exe` at the top, run straight by the `Play-VIctory.cmd` beside it, or alone | `<exe> run <game exe> --console <series-s|series-x> --execute`, with the `VICTORY_*` settings of the `.cmd` beside it | its own settings |
| `leonida-cli` | a Leonida executable without its launch script | the same command line, `LEONIDA_CACHE_DIR` and `LEONIDA_DATA_DIR` in the data folder | built-in defaults |
| `<family>-cli` | any other runtime executable without a starter of its package (`larp-cli`, `acme-cli`, `fork-cli` when it names no settings) | the same command line; `<PREFIX>_CACHE_DIR`/`_DATA_DIR` in the data folder when it reads them | built-in defaults |

A launch script older or newer than the launcher may lack some of the switches the Graphics page passes: those are
left out of the command and named, in the runtime's limits and in the launch log.

**A fork's package** (`fork-package`). Its starters are read by `starters.py`, statically: `cmd` lines (`set`,
`set "X=…"`, `if defined/exist`, `cd`, `call`, `powershell -File … %*`, the program it runs; `rem` and `::` lines
skipped) and a subset of PowerShell (`param()`, `$PSScriptRoot`, variables, `Join-Path`, `Split-Path`,
`Get-Content`, `Test-Path`, `if`/`foreach`, hashtables, `-replace`/`-split`/`-match`, `$env:X = …`,
`Get-ChildItem env:X_* | Remove-Item`, `New-Item -ItemType Directory`, `Set-Location`, `& <exe>` and
`Start-Process -ArgumentList` re-split as Windows splits a command line). A value it cannot know (a file outside the
package, a value computed at run time) is named as a limit, never guessed; known folders (`%LOCALAPPDATA%` …) are
expanded. Per console: the starter that passes `--console <it>` (or `-SeriesS`, `--console=…`); a starter that
passes none is the runtime's own choice, used for the other console when one starter names a console; a console no
starter reaches is a limit. Mapped and said under the runtime: the console switches, `--stream-budget`, the options
file (`key = value`, read at each start as the starter reads it at each launch), the frame rate, the arguments for the
title after `--`, the settings, the settings cleared, the folder it starts in, and the switches of its script it is
started without. The starter's game folder (`game-dir.txt`, a `*_GAME_DIR` variable) is replaced by the launcher's;
when it names another folder, the start says so (`preflight_notes`). The runtime's output goes to the launcher's log,
not to the package's log file (said as a note). Nothing is written into the package.

**A file name decides nothing.** Nothing found is ever run while it is checked; the files are only read:

- the PE header: a 64-bit x64 Windows program (a 32-bit build, a text file named `.exe`, a shortcut are refused);
- the words of the runtime's command line in the file (the `run` subcommand's help, `--execute`, the console names):
  a renamed Windows program or a library test binary named `leonida*.exe` is unsupported;
- the settings prefix of its family, read from the names of the settings in the file (`<PREFIX>_CACHE_DIR`,
  `_DATA_DIR`, `_LOG`, `_DLSS_PATH`, `_FSR_PATH`, `_FRAME_RATE`, `_GAME_DIR`; at least one of the first two, a bounded
  read): `LEONIDA`, `VICTORY` and `LARP` are profiles, any other prefix is a fork with no profile (a limit), none at all
  is a limit too; never a refusal by itself;
- every DLL of its import table, beside it or in Windows (a missing Visual C++ runtime is named with what to install);
- for a script runtime: the script's `param()` block (the switches the launcher needs), a build of the runtime, and
  PowerShell (Windows PowerShell 5.1 for Leonida, PowerShell 7 for VIctory's scripts);
- the game folder before a start: `game_scarlett_master.exe` there and a 64-bit Windows executable.

**Identity.** Kind and family (with its settings prefix), version (`BUILD.txt`, `VERSION`, `version.txt` of a package,
the `Cargo.toml` version of a checkout, else the executable's FileVersion), build (`play`, `diag`, `release`, or the
executable's name), branch and commit (`BUILD.txt`, else `.git` read without git), SHA-256 of the executable (kept
with its size and time, so an unchanged file is not read again; a different one named in `BUILD.txt` is said), and
the starter or `.cmd` its settings come from.

**Status.** Never decided by a file's name. *Supported*: a known family, and everything reaches it (every launcher
setting for a Leonida package; for a fork's package, everything its starter does mapped and verified).
*Partially supported*: it starts the game, and each thing that is not mapped, does not apply or was not verified is
listed. *Unsupported*: it cannot start the game (no runtime command line, not x64, missing DLLs, the executable gone,
its own starter would stop); each reason comes with what to do. An unsupported runtime is never made active. There
is no switch to treat a runtime as compatible.

**Where runtimes come from.** Nothing is looked for without the user asking, except the launcher's own two places:

- the `runtime` folder beside the launcher (a package may bring one), and the checkout the launcher sits in;
- «Add folder…» and «Add executable…» (Windows' own dialogs);
- «Scan a folder…» (packages in that folder, five levels down) and «Scan drives» (each fixed drive's root and, three
  levels down, folders whose names hold gta, leonida, victory, cognac, recomp, runtime, vice, larp or fork, or whose
  starter runs a program with `--execute`; names are hints only, contents decide; system folders, `node_modules`,
  `.git` and build output are skipped; it stops after 45 s or 60,000 folders). A package's executable may sit in its
  `bin\` or `target\<build>\` (the package's own depth, not the scan's); `unins*`, `vc_redist*`, `crashpad*`,
  `dxsetup*`, the game's executable, programs under 1 MB or over 400 MB are not looked at;
- `--runtime PATH` (alias `--repo`) at start: added and made active.

**Remembered** in `runtimes.json` in the launcher's settings folder, with the active one. A runtime is checked again
when the list is shown in another language or by newer checks, with «Check again», and before every start (the
preflight). A record made by older checks (`checks` below `runtimes.CHECKS`, 3) is identified again first: an
executable a package's starter runs becomes that package (a new id), and the active one stays active under it. When
the active one is a Leonida checkout, the launcher looks for its builds and DLSS files there.

**A start.** `runner.play` asks `runtimes.launch_plan`: the preflight names the stage that stops a start (runtime,
game) with what to do, as `409` with `stage` and `problems`; else the adapter's command, its working folder (the
runtime's own) and its environment (a `None` value: a variable taken out of the inherited one, as a package's starter
clears it), and `notes` the runner writes to the launch log (the package's game folder differing from the launcher's,
the output that goes to the launcher's log). A failure to start names the program, the folder and the Windows error, and the
exit codes Windows uses for a missing DLL, a wrong architecture or a failed initialisation are said in words.

Routes: `GET /api/runtimes/list`, `GET /api/runtimes/preflight[?prepare=1]` (`{problems, notes}`), `POST /api/runtimes/add {kind:
folder|file}`, `scan {where: drives|folder}` (a job, `runtimes-scan`), `activate {id}`, `recheck {id?}`, `forget
{id}`, `open-folder {id}`. The diagnostics report names the active runtime (kind, status, version, build, commit,
SHA-256 prefix, problems and limits) and writes runtime folders as `<runtime folder>`.

## Architecture

```
launcher\cognac\
  server.py              the HTTP server: the page, /api, /media, /fonts, the event stream, the window
  CONTRACT.md            the written contract between the parts (read it before changing one)
  backend\common.py      Context (ctx), ApiError, JSON files, Jobs, EventBus, argument checks, small win32 helpers
  backend\config.py      graphics options, profiles, the play command line            (Графика)
  backend\runner.py      starting, stopping and watching a run, stages, run history    (Играть)
  backend\hardware.py    this PC's facts and the once-a-second sampler                 (Мониторинг)
  backend\controls.py    mouse, keyboard and gamepad settings, key remapping           (Управление)
  backend\library.py     mods and saves                                                (Моды, Сохранения)
  backend\maintenance.py tools, storage, logs, file verification, diagnostics          (Инструменты, Хранилище)
  backend\compare.py     two labelled starts and their figures side by side            (Сравнить A/B; loaded by maintenance)
  backend\cognac_package.py  where an active Cognac package keeps its things           (a helper of maintenance and library)
  backend\appearance.py  the launcher's look, the folders, About                       (Настройки, О лаунчере)
  web\index.html, web\js\{app,api,ui,icons,format}.js, web\css\{tokens,base,components}.css   the shell
  web\js\pages\<id>.js, web\css\pages\<id>.css                                         one per page
  web\img\*                                                                            COGNAC's own art
```

`tools/leonida_launcher.py` (the first launcher) is the tested core: the backend loads it by path as `ctx.core` and
reuses its functions (settings, the `@leonida` marks of the scripts, verdicts, facts, the cache checks, mods, saves,
spawning and stopping) instead of writing them again. Each backend module gives `routes(ctx)` (`/api/<module>/<action>`
and `/media/<module>/<action>`), `state(ctx)` (its part of `GET /api/state`) and, where it has threads,
`start(ctx)`/`stop(ctx)`. A module that fails to load is named in a banner and the others go on. The page asks for
`/api/state` at the start, imports the ten page modules one by one (a broken one shows its error on its own page),
routes by the address's hash (`#/graphics`) and keeps one server-sent event stream (`/api/events`: log lines, the
run's state, the live status, hardware samples, job progress, toasts).

Only the runner starts the game, and it stops it gently: it asks the game's window to close (`WM_SYSCOMMAND`
`SC_CLOSE`, as its own close button does, which lets the runtime save its pipeline cache) and ends the process tree
only when the game is still there 20 seconds later. A start is refused while a game runs.

## Security model

With the native window there is no server: one process owns both ends of the pipes, only its own page can send
requests, and it passes the token below with each of them. Started from `CognacLauncher.bat`, the launcher is a local
server with the model of `launcher/serve.py`:

- It binds 127.0.0.1 only. A request whose `Host` is not the loopback address (`viewer/serve.py` `host_allowed`) is
  refused, as is one whose `Origin` is another site or whose `Sec-Fetch-Site` is `cross-site`.
- Each run makes a random token. The page carries it in `<meta name="cognac-token">` and sends it back as
  `X-Cognac-Token` on every `/api` request; an `HttpOnly`, `SameSite=Strict` cookie carries it for the event stream
  and `/media` (pictures, downloads). The page itself (`/`) is served to any request of this PC with a loopback
  `Host` and no foreign `Origin`, so a local program or another tab of a local browser can read the token: the model
  keeps other sites out, not other programs of the same user (the About page says it that way).
- Paths never come from the page. Things are named by an id, an index or a name and looked up in the server's own
  lists; a folder or file the user chooses comes from the system's own dialog, opened by the server in a process of
  its own. Static files are served only from `launcher\cognac\web`, by a whitelist of extensions, with no `..`, no
  absolute path and no device name.
- Every answer has `Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'
  data:; font-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'` (and `sandbox` on `/media`),
  `X-Content-Type-Options: nosniff` and `Cache-Control: no-store`. The page has no inline script or style.
- The background picture you choose is served only while it is a PNG, JPEG or WebP by its first bytes and is 40 MB
  or less (the checks of `launcher/serve.py` `sniff`/`picture_type`).

## The pages

What each control does, and how it reaches the runtime: the start script's switches (`scripts\play-d3d12.ps1`,
explicit, except in the RTX-optimized profile, which passes `-Preset rtx3060-next` exactly as the owner's
`Play-VIctory.cmd` does, so the preset's own lines keep following the script) and the runtime's `LEONIDA_*` variables, which go in one `-MoreText
"LEONIDA_X=v;LEONIDA_Y=v"`. The exact list of options with their ranges is `GET /api/config/schema` and
`GET /api/controls/schema`.

### Играть (Play)

The big button starts `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\play-d3d12.ps1 -Game <folder>
[-Data <folder>]` with the switches of the Graphics and Controls pages (`config.play_command`). **Подготовить
шейдеры** runs the same with `-PrepareOnly` (every shader and pipeline compiled, nothing started). While it runs the
page shows the scripts' stages (`@leonida stage=check|build|shaders|pipelines|start|run`) with the compile's done of
total and time left, then the run's own account of itself, read once a second from
`%LOCALAPPDATA%\Leonida\run-status.json`: the frame rate of the **scene** (the game's FPS; logos and menus are
labelled «заставки и меню (не FPS игры)»), frame times, why long frames were long, the memory and the card. A start
that ends is told by the scripts' verdict (`stage=end verdict=...`, exit codes 2, 70, 75, 76) and goes into the run
history. Before a start the page shows the free RAM and commit and what to close; it never closes a program and never
touches the page file. **ОСТАНОВИТЬ** (after a confirmation) is the gentle stop above. The profile marked
«рекомендуется» is the Monitor module's choice for this PC's card (`hardware.recommend`: on an RTX 3060 with 12 GB
the RTX-optimized profile when the play build exists, else the RTX 3060 profile; else Производительность), with its reason; the Graphics page's badge, its reset and a first start use the same one. The verdict lines come from the first launcher's tested
`core.verdict_text`; the launcher says them in Russian with decimal commas (`runner.russian_text`) and names
leonida.exe's crash codes in Russian. **Последний рабочий профиль** gives back the graphics options of the last start
that got going, through the Graphics module's own setters: ray tracing is not switched back on that way (it needs the
Graphics page's confirmation), and the message says what was left out.

### Установка (Installation)

`backend\install.py`. The game folder (the one holding `game_scarlett_master.exe`, the file the start script checks),
with its version: the names and sizes of the package manifest `game\xbox-*.json` of this checkout (no file is read,
only `os.stat`; the full SHA-256 check stays on the Tools page) and the `Version` of `<Identity>` in
`MicrosoftGame.Config`. The data folder (`-Data`: `cache-2` is the shader and pipeline cache, `LEONIDA_CACHE_DIR`;
`data` the saves), the runtime's builds (`d3d12\target\{play,diag}\leonida.exe`, their `built-with.txt`, the DLSS
and Streamline files), and every folder a start uses with its drive's free room and kind (NVMe, SSD, HDD from the
Hardware page's probe). NVIDIA's `DXCache` is shown and never touched. **Найти на дисках** lists each fixed drive's
root one level deep (folders whose name says gta, leonida, victory, vice or scarlett, and their `Game` folder),
`<drive>:\XboxGames\*\Content`, `VICTORY_GAME_DIR`/`LEONIDA_GAME_DIR`; for data folders the one in use, the older ones
that exist (`<drive>:\LeonidaData`, the old default `%LOCALAPPDATA%\Leonida\d3d12`) and the places of a `CognacData`
folder (`%LOCALAPPDATA%\CognacData`, `<drive>:\CognacData`, made or not): no disk is walked.
A new install keeps saves, settings and caches in `%LOCALAPPDATA%\CognacData`: at its start the launcher writes that
folder into launcher.json when no data folder is set and no older one exists. An install with an older data folder
keeps working with it; nothing is moved by itself. The data folder's card offers **Copy to CognacData…**: the folder
is copied to `CognacData.partial-<time>` beside its place, the copy is checked against its source (the same files,
their sizes, the SHA-256 of every file on both sides), and only then is it renamed to `CognacData` and launcher.json
pointed at it. The old folder is only read, never deleted or renamed: it is the rollback copy (**Switch back**
restores the previous setting and keeps the new copy). When the CognacData folder already holds something, nothing
is copied, merged or switched: both folders are shown side by side and the user chooses which to use. An error, a
cancel or a power cut in the middle leaves the old folder and the setting as they were; the unfinished copy is
removed or stays as `.partial-<time>` with `COGNAC-UNFINISHED-COPY.txt` in it. The copy needs as much free room as
the folder holds plus 1 GB, is refused while the game or a shader preparation runs, and the game is not started
while it runs. `data-migration.json` in the settings folder keeps what was done.
A start is refused with the exact reason (`install.launch_problems`) when the game folder or its executable is
missing, the data folder cannot be made or written, or the caches' drive has under 1 GB free (the script's own stop;
under 6 GB is a warning). When `..\Launcher\Play-VIctory.cmd` sits beside the game folder, the page compares it word
by word with the RTX-optimized profile's command and names each switch that differs (on the owner's PC: none but
`-Data` while COGNAC keeps its own data folder). **Перенести…** moves the data folder (on one drive a rename; on
another a copy, checked by count and size, and the old folder renamed `.old-<time>`, never deleted); **Убрать старый
кэш** moves `<data>\cache` (the renderer's cache of before, which the runtime no longer reads) into
`cache-quarantine`. Both need a confirmation and are refused while the game or a shader preparation runs.

### Оборудование (Hardware)

`backend\gpu_probe.py` runs in a process of its own (at the start, with each reading of the facts, and on
**Проверить снова**; never in a test's preview) and asks the system itself: DXGI for the adapters, Direct3D 12
`CheckFeatureSupport` for the feature level, shader model, mesh shaders, ray tracing tier and wave size, NVML for the
architecture, memory bus and clock (bandwidth = bus x clock x 2 / 8) and PCIe link, `IOCTL_STORAGE_QUERY_PROPERTY`
for each drive's bus and seek penalty, `EnumDisplaySettings` for the screens, `GetSystemPowerStatus` for a battery
and `IsProcessorFeaturePresent` for AVX2. The page shows the runtime's requirements (x64, AVX2, shader model 6.6,
mesh shaders: `d3d12\README.md`) as met or not. **Подобрать и применить** (Auto Detect & Optimize,
`hardware.explain_for`) picks a profile from what was read, never from the card's name alone, and lists every
factor and its effect: no NVIDIA RTX card means no DLSS; under 6 GB of video memory Производительность, under 10 GB
or under 30 GB of RAM Лёгкая графика; Ampere, Ada or Blackwell with DLSS and 11 GB or more the RTX-optimized profile
(the RTX 3060 profile without a play build); else Баланс. A laptop card is offered a 30 frames cap; a hard disk, a
drive with under 6 GB free and a cap that does not divide the screen's refresh rate are warned of. Frame generation is
shown as the card's (Ada, Blackwell) and never offered on the RTX 3060. Only the RTX 3060 12 GB has measured runs;
for any other card the page says the choice is made without them. The profile is applied only after a confirmation,
through the Graphics module, and can be changed there at any time. The number of shader build processes it shows is
the Shader Center's rule: logical processors minus 2, at most 14, and at most (free commit - 3 GB) / 1 GB.

### Графика (Graphics)

Profiles (whole option sets; `backend\config.py` `PROFILES`). On Series S the start scripts accept only `-Dlss
quality` (the title renders 1280x720 and nothing else), so the profiles differ in the title's own graphics set, never
in the DLSS mode:

| Profile | Console, picture | Title set | Cap | Sharpen | Anisotropy |
| --- | --- | --- | --- | --- | --- |
| Производительность | Series S, DLSS quality | `-TitleGraphics performance` (the shortest draw distances, the least grass) | 30 | 0.4 | 16 (the set's) |
| Лёгкая графика | Series S, DLSS quality | `-TitleGraphics lite` | 30 | 0.4 | 16 (the set's) |
| Баланс | Series S, DLSS quality | `-TitleGraphics balanced` | 30 | 0.4 | 16 (the set's) |
| Качество | Series S, DLSS quality | `-TitleGraphics quality` | 30 | 0.4 | 16 (the set's) |
| Ультра | Series S, DLSS quality, plus `LEONIDA_SAMPLER_MIN_ANISO=16`, `LEONIDA_SHADOW_BILINEAR=1`, water reflection 1024x512, mip bias -0.5 | `quality` | 30 | 0.4 | 16 (the set's) |
| RTX 3060 12 GB | what `-Preset rtx3060-12gb` gives (Series S, DLSS quality, the balanced set, sharpening 0.4, cap 30), plus fullscreen and `-PresentScale fit` | `balanced` | 30 (20 or none offered) | 0.4 | 16 (the set's) |
| RTX-оптимизированный (rtx3060-next) | exactly `Play-VIctory.cmd`: `-Preset rtx3060-next -FpsCap 40 -MoreText "LEONIDA_FPS_CAP_CUTSCENE=25" -Fullscreen -PresentScale fit -Build play`; the preset itself gives Series S, DLSS quality, the balanced set, sharpening 0.4 and the RTX 3060 12 GB candidates (read from the script) | `balanced` | 40 (30, 60, 20 or none offered); 25 in cutscenes | 0.4 | 16 |
| Свои настройки | whatever you changed | | | | |

The anisotropy of every profile is «Как в наборе»: each named set writes 16 itself, so no `-Anisotropy` is passed.
No measurement compares the performance and lite sets yet; the page does not call either the lightest. The first
profile, and the one «Сбросить» goes back to, is the launcher's one recommendation (`hardware.recommend_for`: on an
RTX 3060 with 12 GB the RTX-optimized profile when `d3d12\target\play\leonida.exe` exists, else the RTX 3060
profile; else Производительность), the same the Play and Monitor pages show.

Every profile has `-Stable`, `-QuietLog`, shader precompile on, ray tracing off and no frame generation. A profile's
frame rate is never promised: the page shows the last **measured** run of each profile from the run history (a run
counts after 20 seconds of the scene; the card says how long the scene ran and how many frames it had). For
reference, measured on an RTX 3060 12 GB, Ryzen 7 5700X, 32 GB, 2560x1440 screen (2026-12-01): Series S with DLSS
quality and the title's performance set, fullscreen, gave 21.4 frames a second on average over the steady part of the
scene (median frame 43 ms), 7.5 for the slowest 1 % of the whole scene, the card 93 % busy; the frame there is bound
by one CPU thread. The Производительность card shows that reference only until this PC has a measured run of it. The
lighter title sets and a shorter draw distance are offered one click away as things to try; their cost on this PC is
not measured, and the page and the Monitor page say so in the same words.

| Control | Reaches the runtime as |
| --- | --- |
| Профиль консоли | `-SeriesS` (1280x720 rendered, 1920x1080 output; about 27 GB of commit) or `-SeriesX` (2560x1440 output, about 34 GB; warned on under 48 GB of RAM) |
| Во весь экран, Заполнение экрана | `-Fullscreen` (borderless over the monitor; the runtime scales the picture itself), `-PresentScale fit\|stretch` |
| Масштабирование, Режим DLSS | `-Dlss quality` (Series S); `balanced`/`performance` with `-SeriesX` only (greyed on Series S, with the reason); `-NoDlss` is the plain stretch (jagged, diagnostic only) |
| Сглаживание | read-only: DLSS is the only anti-aliasing (the title renders jittered and leaves it to its upscaler) |
| Динамическое разрешение | Series X only (`-Lowest`); on Series S unavailable: it renders a fixed 1280x720 |
| Резкость | `-Sharpen 0..1` (0.4 suits DLSS, 0.2 the stretch) |
| Набор настроек игры | `-TitleGraphics performance\|lite\|balanced\|quality\|original\|keep` (the title's `settings.xml`, the first file kept as `settings.xml.original`). With `original` or `keep` only the keys picked here (not «Как в наборе») are written over the file |
| Анизотропная фильтрация | «Как в наборе» (no switch: the named sets write 16, `original`/`keep` leave the file's value), or `-Anisotropy 0\|2\|4\|8\|16`, passed only when it differs from what the set writes. 0 writes a zero (the script calls it the title's own filtering) |
| Дальность прорисовки, трава, затенение в углах, тени частиц, длинные тени, отражения на воде, смещение mip, машины в высокой детализации | `-TitleSet "lodScale=..;grassLod=..;ssroSampleCount=..;shadowParticleShadows=..;shadowLongShadows=..;waterReflectionSSR=..;manualMipBias=..;vehicleHDCount=.."` (cost not measured yet: marked экспериментально) |
| Размытие в движении | `-MotionBlur` |
| Освещение (ray tracing off) | `LEONIDA_AMBIENT` 0.5..1.2, `LEONIDA_AMBIENT_FLOOR` 0..0.6, `LEONIDA_AMBIENT_AIR` 1..3, `LEONIDA_REFLECT_MOST` 0.3..1 |
| Трассировка лучей | `-RayTracing` (a red warning and a confirmation: 3 to 7 FPS measured on an RTX 4060 Ti, up to 4 GB more video memory, minutes of shader builds) |
| Ограничение кадров | `-FpsCap 0\|10..240` |
| Ограничение в роликах | `LEONIDA_FPS_CAP_CUTSCENE=20\|24\|25\|30` (the runtime's letterbox detector, `frame.rs`/`letterbox.rs`; not yet in `switches.md`) |
| Анизотропия сэмплеров, сглаженные тени | `LEONIDA_SAMPLER_MIN_ANISO=4\|8\|16`, `LEONIDA_SHADOW_BILINEAR=1` (`sampler.rs`; not yet in `switches.md`) |
| Отражения на воде (разрешение) | `-TitleSet "waterReflectionResX=..;waterReflectionResY=.."`: 256x128, 512x256 or 1024x512, written only when it differs from the set's own |
| Показывать кадр сразу (tearing) | `LEONIDA_TEARING=1` (G-SYNC/FreeSync screens; off by default) |
| Экспериментальные ускорения | each `LEONIDA_*` switch that `d3d12\docs\switches.md` lists at the time (`LEONIDA_SEND_THREAD`, `LEONIDA_PRELUDE_ASIDE`, `LEONIDA_BAR_POOL`, `LEONIDA_CAST_QUICK`), off by default, «измеряется», with that row's text. `config.py` reads the doc at run time: on the evening of 2026-12-02 it listed `LEONIDA_SEND_THREAD`, `LEONIDA_PRELUDE_ASIDE` and `LEONIDA_CAST_QUICK` (shown), not `LEONIDA_BAR_POOL` (hidden) |
| Диагностика | `-Log` instead of `-QuietLog`, `-Capture`, `-Measure`, `-NoPrecompile`, `-SkipMemoryCheck`, `-Build play` |

The command can be tried without starting anything (`POST /api/config/dry-run`): the start script with `-DryRun
-SkipMemoryCheck` prints the memory check, the `@leonida picture ...` line and every `LEONIDA_` setting.

### Управление (Controls)

The runtime's keyboard-and-mouse pad and its gamepads (`d3d12\README.md` "Keyboard and mouse",
`gameinput.rs`, `gameinput\kbm.rs`, [gameinput.md](gameinput.md)). Gamepads (Xbox, DualSense, DualShock) need no
settings; the runtime sees which device is in use itself.

| Control | Variable |
| --- | --- |
| Чувствительность мыши, инверсия, кривая, мёртвая зона, обзор мышью | `LEONIDA_MOUSE_SENSITIVITY` 0.1..10, `LEONIDA_MOUSE_INVERT_Y`, `LEONIDA_MOUSE_CURVE` 0.2..2.0, `LEONIDA_MOUSE_DEADZONE` 0..0.9, `LEONIDA_MOUSE_LOOK` |
| Раскладка | `LEONIDA_KBM=classic` (the old single table) or unset (tables for on foot and driving), `LEONIDA_KBM_DRIVE on\|off\|auto` |
| Подсказки кнопок | `LEONIDA_PROMPTS auto\|keyboard\|xbox\|playstation` |
| Переназначение клавиш | `LEONIDA_KBM_REMAP="<key>:<as>,..."`: pressing `<key>` counts as the built-in layout's key `<as>`; a key named on the left is no longer itself; `<key>:None` makes it do nothing |

Remapping is a table of keys, not of actions: W walks on foot and accelerates in a vehicle, and the key that takes
its place takes both meanings, so the page shows one binding per layout key with both meanings side by side. The
prompts the title draws do not follow a remapped key, Windows keeps its own Alt shortcuts, and a real gamepad is not
affected.

The settings are kept in `controls.json` in the launcher's settings folder (`%APPDATA%\Leonida\cognac`). Only the
values that differ from the runtime's defaults are passed: `controls.more_text(ctx)` gives them as `LEONIDA_X=value`
words and `config.play_command` merges them into its one `-MoreText`, so the page's «Что получит игра при запуске»
is the command's own. Routes: `GET /api/controls/schema`, `/state`, `/devices` (the four XInput slots: connected or
not), `/glyphs`; `POST /api/controls/option`, `/bind`, `/unbind`, `/reset`, `/remap` (each with `dry_run` to see the
result first).

### Моды, Сохранения (Mods, Saves)

Mods are the folders of the mods folder with a `mod.json` (`tools/leonida_mods.py`): enable or disable each; two
enabled mods that swap the same model (or both set the camera) are shown as a conflict. leonida.exe (the D3D12
runtime) reads `mod.json` for Lua mods only (`d3d12/crates/leonida-lua/src/manifest.rs`): `archetype_swaps` and
`camera` belong to gta6rt's format, and the page says so. leonida.exe looks for a `mods` folder beside itself and
above; when the mods folder in use is another one, a start passes it as `LEONIDA_MODS=<folder>` (`library.more_text`,
merged into `-MoreText` like the controls'). Lua mods: [lua-modding.md](lua-modding.md). Saves are
the runtime's save containers (`tools/leonida_saves.py`): back up, restore, duplicate, delete (moved to the backups
folder, not erased), export and import. Every change to the saves asks for a confirmation and is refused while the
game runs: one this launcher started, one whose `run-status.json` names a live process, or any `leonida.exe` in the
process list (a direct run writes no status file; `ctx.game_running`, one NtQuerySystemInformation call), and while
this launcher prepares the shaders (said as «Идёт подготовка шейдеров»).

With a Cognac package as the active runtime both pages are about that package (`backend/cognac_package.py`): the saves
are those of `<package>\data\7952987A\saves`, with the backups in `<package>\data\save-backups`; Mods lists the `.dll`
and `.asi` files `Cognac.exe` loads from its `mods` folder and says when the switch «Моды» is off. The launcher installs,
changes and checks none of those files, and `mod.json` mods are left to the runtime that reads them.

### Мониторинг (Monitor)

This PC's facts (processor, cards with their memory and driver, RAM, commit, page files, drives) and a sample every
second (each processor's load, memory, the card through `nvidia-smi`, and while a run is live the run's own
`run-status.json`), kept for 15 minutes; the programs holding the most memory. Nothing on the PC is changed.

«Последний сеанс» shows the figures of the newest session a Cognac package saved (`logs\runs\<session>\frames.csv`).
A hitch there is a frame longer than 100 ms **and** longer than two medians of its scene (`hitches` in
`backend/compare.py`), so the ordinary frames of a heavy scene are not called hitches.

### Журналы (Logs)

The start script's logs in `%LOCALAPPDATA%\Leonida\logs` (`play-*.log`, the newest kept by the script itself),
newest first, with the verdict of the run when this launcher started it; the end of the chosen log (200, 1000 or
5000 lines, or only its errors and warnings) with its last error line, and the last error of this session's output.
Read only: old logs are cleaned on the Storage page.

### Инструменты, Хранилище (Tools, Storage)

Checking the game folder against the package manifest `game\xbox-*.json` (quick: names and sizes; full: SHA-256),
the shader and pipeline cache with its certainly broken files moved to `<data>\cache-quarantine`
(`core.damaged_cache_files`/`quarantine`), the logs (`%LOCALAPPDATA%\Leonida\logs`), a report for a bug, `-DryRun`,
`-PrepareOnly`, a rebuild (`d3d12\scripts\build-nvidia.ps1`, `-Profile play`), NVIDIA's DLSS files, and resetting the
launcher's own settings (copied to `cognac\backup-<time>` first). Every long or destructive one asks first, is a
job with progress and cancel, and is refused while the game runs where the first launcher refuses it; the backend
also refuses each destructive route without `confirm: true` from the page. A clean-up never goes through a symbolic
link or an NTFS junction: one is not listed, one met inside a folder is removed as the link itself, and an item is
removed only when its real path (`os.path.realpath`) lies inside the folder. «Вернуть графику игры к исходной» puts
the title's file back to its first values at the next start (`config.restore_title_file`: `-TitleGraphics original`
with the anisotropy and every single key «Как в наборе» and no motion blur, so nothing is written over it).

The report for a bug names the game, data, mods and settings folders (`<папка игры>`, `<папка данных>`, ...) and the
home folder as `~`, and leaves out the line of the programs that run on this PC.

With a Cognac package as the active runtime the cards are the package's: its cache is only counted (it is filled by
play and by `-WarmCache`), the logs are `<package>\logs` with the kept sessions, «Сборки рантайма» shows `Cognac.exe`
with its version and «Исходники Cognac» (`runtime-src` beside the launcher). «Собрать Cognac.exe» runs
`runtime-src\build-city.ps1` after a confirmation; a ready-made package without the sources says that building needs
them. A build never replaces the files of the package that is in use.

**Сравнить A/B** (`#/tools/compare`, `backend/compare.py`) judges a change by figures. It prepares two sides, two
runtimes or two profiles of one, with the same settings; a start button writes that side's `cognac-settings.json`,
starts the game with a label (`launch.ps1 -Label`) and puts the former settings and the former active runtime back
when the game has ended (after a power cut: at the launcher's next start). Two profiles differ in the profile, in the
switches it turns on and in the sharpness that choosing it on the Graphics page gives; the page names both numbers and
both filters. The figures come from the sessions' own `frames.csv` through `tools/compare_ab.py` and
`tools/analyze_frames.py`: FPS, 1 % low, p95, p99 and the frames over 100 and 250 ms a minute, for the whole world and
for its dense scenes, each with the sessions it comes from. A verdict needs two sessions a side. When the picture settings
of the sessions differ the page says so and does not compare. A session that crashed or has no usable frame times is
listed and not counted; one shorter than 2.5 minutes is counted with the remark that its low figures are not reliable.
The route is the player's to repeat: same save, time, weather, 3 to 5 minutes. A package whose script saves no
`frames.csv` (Cognac Next today) cannot be a side.

### Настройки (Settings)

`backend\appearance.py`, `web\js\pages\settings.js`.

- **Папки**: the game folder (it must hold `game_scarlett_master.exe`; a folder without it is refused with that
  reason), the data folder (a new install: `%LOCALAPPDATA%\CognacData`, which is also what **Reset** gives back; an
  older data folder stays in use until it is copied on the Installation page; it must be creatable and
  writable, `core.data_dir_problem`; not changed while the game runs) and the mods folder (default `<repo>\mods`).
  Each is chosen in Windows' own folder dialog (a path is never typed into the page), shows the free room of its
  drive, opens in Explorer, and the data and mods folders go back to their default with one click. They are kept in
  `%APPDATA%\Leonida\launcher.json`, the first launcher's file, so both launchers use the same folders.
- **Внешний вид**: the accent (violet, pink, cyan, green, orange, gold, red, blue; hovering a swatch previews it, a
  click keeps it), the background (the COGNAC banner by default, the dusk glow, the sunset, a plain dark one, or a
  picture of your own: PNG, JPEG or WebP up to 40 MB, chosen in Windows' file dialog; only its path is kept and it is
  never copied), animations on or off (Windows' own "animation effects" switch turns them off as well), the
  interface scale (90 to 150 %, on top of Windows' scaling) and the compact rail (icons only at any width; the shell
  sets `html[data-rail="compact"]`, and folds the rail that way by itself under 1100 px). Reset puts all of it back.
- **Поведение**: a message on every page of the launcher when a shader compile of a start that took longer than 30
  seconds has ended (on by default; the backend watches the runner's `run` events), and the same message as a Windows
  notification while the launcher's window is minimised or in the background. That one needs the permission of the
  window's browser, asked with «Разрешить» (the page shows what the browser says: allowed, refused, or not asked);
  each start of the launcher has an address of its own, so the browser may ask again.
- **Runtime** (first): the runtimes the launcher knows, each with its status, identity, problems and limits; see
  [Runtimes](#runtimes).
- **Язык**: English (the default) or Russian. The page reloads in the language chosen; the backend's texts follow
  it at once (`appearance.json`, `language`).

### О лаунчере (About)

The emblem and wordmark, the launcher's version (`appearance.VERSION`, 1.2.1), the checkout's commit and its date,
the runtime's builds (`d3d12\target\play` and `diag`: when built, size, the features of `built-with.txt`), whether
NVIDIA's DLSS files are in place, the package manifest, Python and Windows; what the launcher is and is not; the
credits, read at run time: first the original Leonida project by NotRexed and contributors (the Credits of
[README.md](../README.md#credits)), then the runtime's direct origin trustno1-coder/VIctory-NVIDIA (the opening
paragraph of [d3d12/README.md](../d3d12/README.md)), the Credits section of
[d3d12/README.md](../d3d12/README.md#credits) and the `ABOUT` text of `tools/leonida_launcher.py`; the licence notice
with the repository's `LICENSE` shown in a dialog.
Links are shown as text to copy: the launcher's window opens nothing outside itself. No absolute path of the PC is
shown there (paths are relative to the checkout or written with `%APPDATA%`).

## Words

The interface names each thing one way: «рантайм» for the runtime (About defines it once: «рантайм Leonida
Continued (слой совместимости, d3d12)»), «сборка шейдеров» for the pipeline compile (with «конвейеры (PSO)» in hints
only), «выделяемая память» for Windows' commit (each page that shows it says once that it is RAM plus the page file),
«1 % худших кадров» and «0,1 % худших кадров» for the lows, «журнал» for a log, «старый лаунчер Leonida» for the first
launcher, «Масштабирование» for the upscaler, «Ограничение кадров» for the frame cap, «Набор настроек игры» for the
title's own set. The words of a start's picture come from one place (`format.js`: `upscaler`, `titleSet`,
`picture`), so the Play, Graphics and Tools pages say the same.

## What is shown as unavailable, and why

A feature the runtime does not have is shown in place of its control as «Недоступно» with the true reason, never as
a working control and never silently left out:

| Feature | Reason |
| --- | --- |
| FSR (the title's own FidelityFX upscaler) | its translated shaders take about 150 ms a frame on a PC card |
| FSR 3 frame generation | needs AMD's two signed DLLs in `d3d12\amd-sdk\FidelityFX\bin`, which are not there |
| DLSS Frame Generation | needs an RTX 40 or 50 card (shown as unavailable on an RTX 3060); generated frames are never counted as real FPS |
| DLSS balanced/performance on Series S | the scripts accept only `-Dlss quality` there (1280x720 rendered); other modes showed a black world |
| Dynamic resolution on Series S | the Series S profile renders a fixed 1280x720 |
| HDR | the runtime presents SDR only |
| Exclusive fullscreen, a resolution list | there is only borderless fullscreen, and the output is the console profile's (1920x1080 on Series S) |
| Windows notification at the end of a compile (Settings), when the window's browser has refused it or cannot show one | the browser's own answer is shown; the message still appears inside the launcher |
| Экспериментальные ускорения (Graphics) | a switch `d3d12\docs\switches.md` does not list is hidden, not greyed (`LEONIDA_BAR_POOL` on 2026-12-02; see the Graphics table) |

Not offered at all, because nothing would honour them yet: "start the game after preparing" (Play already prepares
the shaders and then starts in one go; Prepare is a separate button) and "check the game files before every start"
(the check is on the Tools page).

## Where settings are kept

| File | What |
| --- | --- |
| `%APPDATA%\Leonida\launcher.json` | the game, data and mods folders, shared with the first launcher (`core.load_settings`/`save_settings`) |
| `%APPDATA%\Leonida\cognac\appearance.json` | accent, motion, background and the chosen picture's path, interface scale, the compile message |
| `%APPDATA%\Leonida\cognac\config.json`, `config-runs.json` | the graphics profile and options; the last measured run of each profile |
| `%APPDATA%\Leonida\cognac\controls.json` | mouse, keyboard and gamepad settings, the key remap |
| `%APPDATA%\Leonida\cognac\runs.json` | the run history (the last 50 runs) |
| `%APPDATA%\Leonida\cognac\settings-format.json` | the format of these files (2 since 2026-12-06) and each migration: before a file is written in a newer format, every file of the folder (and `launcher.json`) is copied to `backup-<time>-format<n>\`; nothing is deleted, and a newer format than the launcher knows is left as it is |
| `%APPDATA%\Leonida\cognac\*.json` | the other pages' own files |
| `%LOCALAPPDATA%\Leonida\cognac-launcher.json`, `cognac-webview\` | the running launcher's address, the app window's profile |

Each file is written whole or not at all (a `.part` file, then one rename), UTF-8 with `\n`; a file that is not JSON
is kept beside itself as `<name>.json.corrupt` and the defaults are used.

## Tests

None of them needs the game, a GPU or the network; each runs with a settings folder of its own in the temp folder and
starts nothing.

```powershell
python -I tests\test_cognac_integration.py   # the whole launcher in preview mode: every route, every page file
python -I tests\test_cognac_server.py        # the server and backend\common.py (security, envelope, events, jobs)
python -I tests\test_cognac_appearance.py    # Settings and About: prefs, pictures, folders, about data, HTTP routes
python -I tests\test_cognac_install.py      # Installation and Hardware: folders, detection, format, capabilities
python -I tests\test_cognac_runtimes.py     # the runtime provider: adapters, checks, statuses, registry, scan
python -I tests\test_cognac_<area>.py        # each other part's own file (config, runner, hardware, controls, ...)
node --input-type=module --check < launcher\cognac\web\js\pages\settings.js   # syntax of a page module
python -I launcher\cognac\server.py --no-run --no-window --port 8791          # a preview to look at, starts nothing
```

`tests\test_cognac_integration.py` starts `server.py` itself (`--no-run`, a temp settings folder with a made-up game
folder, mods and saves, a free port), checks that the page and every file it, its CSS and the sixteen page modules name
are served, that each page module is there and linked (and passes `node --check` when Node.js is installed), that
`/api/state` names all ten backend modules "ok", then calls every route of every module (the backend's own route
table: a new route without a call in the sweep fails the test) and checks the envelope, the status expected, no 5xx,
jobs that end without an internal error, the controls' and the mods folder's variables in config's `-MoreText`, the
runner's preview command equal to config's, and no traceback on the server's console. It never confirms a clean-up of
a real folder: the logs, captures and NVIDIA's shader cache are only listed.

`tests\test_cognac_appearance.py` checks that the preferences are validated and round-trip, that `state()` gives
the shell's shape, that a picture is accepted by its first bytes (PNG, JPEG, WebP) and refused otherwise or over the
limit and is served under `/media` only with the cookie and while it stays usable, that the folders are checked on
temp folders and kept in `launcher.json` with its other keys, that the dialogs are refused in preview, that the About
data has the licence, the credits and the unofficial statement and no absolute path, and that the end of a long
compile is told once.

## Licence and credits

The launcher is part of Leonida Continued and is licensed GPL-3.0-or-later, as the runtime; see
[LICENSE](../LICENSE). Leonida Continued continues Leonida by NotRexed and its contributors, to whom the work up to
that point belongs ([README.md](../README.md#credits)). The runtime came to Leonida through
trustno1-coder/VIctory-NVIDIA ([d3d12/README.md](../d3d12/README.md)), and the launcher is built on the work of the
people and projects in the Credits of [d3d12/README.md](../d3d12/README.md#credits): VIctory by Marvisak and its
contributors (the loader, the runtime services, the Direct3D 12 back end, the shader recompiler),
avatarmanz/VIctory-7900XTX, fxceless/victory-fork, DexNom/VIctory, Belobug/VIctory-Belobug-AMD, FQY55kai/ZJOU-VICTORY,
myokex/victory-amd and the others named there.
NVIDIA's DLSS is fetched by you, under NVIDIA's own licence, and is not part of the repository. The fonts the page
uses (IBM Plex Sans, Chakra Petch, JetBrains Mono, in `launcher\native\fonts`) are under the SIL Open Font License.
The launcher's code was written with the help of Claude Code.
