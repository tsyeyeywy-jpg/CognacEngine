# Cognac Launcher: runtimes

The launcher does not start the game itself. A **runtime** does: the project's own Cognac runtime, or a build of
Leonida, VIctory, LARP or any other fork of the VIctory family. The archive `Cognac-<version>-with-runtime-…` has the
Cognac runtime in it; the portable launcher has none, and its update centre (the Components page) can fetch it. Other
runtimes come from their own projects, under their own licences (the whole family is GPL-3.0; a build you share must
come with its source).

## Which runtimes work

**The Cognac runtime** is a folder with `cognac-runtime.json`, `bin\Cognac.exe`, `bin\launch.ps1`,
`cognac-settings.json` and `tools\presets\settings-city-v2.ini`. Put the complete package under `runtime\`, or choose
its folder in Settings. The game, the runtime, mods and saves are separate from the launcher: Settings → Folders
points at the game. Play and Prepare use the same settings and the same local caches. A runtime may say what it can do
in `cognac-features.json`; the launcher offers only the switches the chosen runtime names there, and one without that
file gets what every Cognac runtime has had since 1.3.1.5.

Several runtimes may stand side by side, each in its own folder with its own data and cache: the one you play, a new
build to try, the experimental Cognac Next. The launcher starts the active one, and changing it is one click.

**Components** installs only the files listed in `launcher/cognac/backend/components.json`, each checked against its
SHA-256. Import takes a folder you extracted yourself, with the same check. The optional libraries (INT8, XeSS,
frame generation, Frame Warp, neural rendering) need a runtime that has the feature; installing one does not turn
anything on.

Three files are import-only: the launcher may not redistribute them and has no address to download them from, so you
point it at a copy you already have. NVIDIA's `nvngx_dlssnr.dll` 310.9.16.0 (for `bin\dlss`) and an openNR
compat-fp16-310.9.16 build (for `bin\dlss-nr-compat`) are taken by their pinned SHA-256 (and size) alone. NVIDIA's
`nvngx_latewarp.dll` for Reflex 2 Frame Warp (for `bin\dlss`; it ships with games that have Reflex 2) has no known
hash and is taken by its Authenticode signature instead: a 64-bit DLL validly signed by NVIDIA Corporation, as Windows
itself judges it, without the network. Removing one of them moves it into the runtime's `backup` folder.

**Updates** are described in [cognac_install.md](cognac_install.md).

| Kind | What you add | Status you can expect |
| --- | --- | --- |
| Leonida package or checkout | the folder that holds `scripts\play-d3d12.ps1` and `d3d12\target\play\leonida.exe` (or `diag`, `release`) | **Supported**: every launcher setting reaches it (graphics, shader preparation, live frame numbers, presets) |
| A fork's package (LARP, or a fork the launcher has never seen) | the package folder: its executable at the top, in `bin\` or in `target\{release,diag,play}\`, and the `.cmd`/`.bat` starters that come with it | **Supported** when the fork is one the launcher knows (LEONIDA, VICTORY, LARP) and everything its starter does is mapped; else **Partially supported**, with each thing not mapped named |
| VIctory executable | the runtime `.exe` (with the `Play-VIctory.cmd` it came with beside it, if any) | **Partially supported**: it starts the game with its own settings; the launcher's Graphics page does not apply |
| VIctory checkout | the folder with `scripts\play.ps1` and `target\diag\victory.exe` (needs PowerShell 7) | **Partially supported** |
| Any runtime executable alone | the `.exe` without its package | **Partially supported**: started with the command line its help shows and its built-in defaults |

Anything else is **Unsupported**, with the reason.

## How a fork is recognised

A file's name decides nothing: a `larp.exe`, `leonida.exe` or `victory.exe` is what its contents say. The launcher
reads each file (it never runs it) and checks:

1. **A 64-bit Windows program** (its PE header), with **every DLL it imports** beside it or in Windows.
2. **The VIctory family's command line**: the words of the `run` subcommand's help (`--execute`, `series-s`,
   `series-x`). A program without them is not a runtime, whatever its name.
3. **Its family**, from the names of the settings it reads: a runtime reads `<PREFIX>_CACHE_DIR`, `<PREFIX>_DATA_DIR`
   and the like, so `LARP_CACHE_DIR` makes it LARP and `ACME_CACHE_DIR` makes it "Fork ACME". Leonida, VIctory and
   LARP are the families the launcher has profiles of; any other prefix is a fork it has never checked. A build that
   names no such setting is still a runtime: that is said as a limit (where it keeps its cache and saves is its own
   choice).
4. **How its package starts it.** The `.cmd`/`.bat` files at the top of the package, and the PowerShell scripts they
   call, are **read, never run**: which program they start with `--execute`, the arguments in their order and their
   own spelling (`--console series-s`, `-SeriesS`, `--console=series-x`, …), the settings they set (`set "X=…"`,
   `$env:X = '…'`; commented lines are not settings), the settings they clear, the folder they start in, the options
   file they read (`key = value`), the arguments for the game after `--`, and the game folder they read
   (`game-dir.txt`, also through `set /p X=<game-dir.txt` in a `.cmd`). A package that was never set up (its
   `configure.cmd` not run yet, so no `game-dir.txt`) is read as one that was: its starter's check for that file
   holds, because the launcher passes its own game folder in its place.
5. **Its consoles.** A package whose starters cover one console only, through a switch of the script they call
   (`series-s.cmd` → `bin\launch.ps1 -SeriesS`), gets the other console from that script without the switch, as the
   package's own `series-x.cmd` would start it. This is named under the runtime.

The launch is then the one the package's own starter makes: the same program, the same arguments in the same order,
the same settings, the same folder, with two differences that are always said: the game folder is the launcher's
(Settings → Folders), and the runtime's output goes to the launcher's log instead of the package's log file.

## What makes a fork Partially supported

Each of these is listed under the runtime, as a reason:

- the fork is one the launcher has no profile of (any prefix but LEONIDA, VICTORY, LARP);
- its starter does something the reader does not follow (a loop over a file, a value computed at run time, a call
  outside the package): the line is named, never guessed;
- its starter passes an argument the launcher does not know (it is passed as the starter passes it);
- no starter starts it as one of the consoles (the console choice does not reach it);
- its starter creates a folder before the start (for example `cache\`) that is not there: the launcher never writes
  into the package, so whether the runtime creates it itself is not verified;
- a folder a setting names (DLSS, FSR) is not in the package;
- its settings prefix is not the one its launch script uses;
- there is no starter: it runs with its help's command line and its built-in defaults.

It is **Unsupported** when it cannot start the game: not a Windows program, not 64-bit, no runtime command line,
missing DLLs, the executable gone, or its own starter would stop (for example an `options.ini` line the starter
refuses).

The launcher writes nothing into a runtime's package: `game-dir.txt`, `options.ini`, `cache\` and `data\` stay as you
left them. When `game-dir.txt` names another folder than the launcher's game folder, the start says so and uses the
launcher's; the file is not changed.

## Add a runtime

In **Settings → Runtime**:

- **Add folder…** — a package (Leonida, LARP, a fork), a Leonida or VIctory checkout, or a folder that holds a runtime
  `.exe`. When the folder holds none in a layout of its own, its folders one level down are looked at (the folder a
  ZIP was extracted into, or a package that keeps its runtime in `Launcher\` beside `Game\`).
- **Add executable…** — the runtime `.exe` itself. When a starter of its package runs it, the whole package is added.
- **Scan a folder…** — looks in a folder you choose (packages five levels down; a package's executable may sit in its
  `bin\` or `target\<build>\`).
- **Scan drives** — looks at each fixed drive's top folders whose names say gta, leonida, victory, cognac, recomp,
  runtime, vice, larp or fork, and folders whose starter runs a program with `--execute`. It takes up to 45 seconds and
  only reads files.
- Or put the runtime in the `runtime` folder of the launcher package, and a second one (the experimental Cognac Next)
  in `runtime-next`: both are found at the next start. The one in `runtime` is the active one until you choose another.
- Or start the launcher with `--runtime "D:\path to\the runtime"` (a folder or an `.exe`).

Nothing is looked for without you asking, except the launcher's own `runtime` and `runtime-next` folders.

## Switch runtimes

Each runtime shows its kind and family (with its settings prefix), version, build, branch, commit, SHA-256, the
starter it is started through for each console, the settings that starter passes and the ones it clears, what was
mapped from it, and its problems or the reasons it is partial. **Use this runtime** makes it the active one; the next
start uses it. Several runtimes can be kept and switched at any time, with no reinstall. **Check again** re-reads one
(after you rebuild or update it); **Check all** re-reads them all; **Forget** removes it from the list (its files are
not touched).

The list is kept in `%APPDATA%\Leonida\cognac\runtimes.json`. The launcher checks the active runtime again before
every start. A list written by an older launcher keeps working: its runtimes are identified again (an executable a
package's starter runs becomes that package), and the active one stays active.

## Common problems

| What the launcher says | What to do |
| --- | --- |
| No runtime is selected | add one as above |
| … does not have the runtime command line the launcher uses | this file is not a runtime (or a build too different): choose the runtime's own `.exe` |
| … is not a 64-bit x64 program | use the 64-bit build |
| DLLs the runtime needs are missing: vcruntime… / msvcp… | install the Microsoft Visual C++ Redistributable (x64) from Microsoft |
| DLLs the runtime needs are missing: (others) | put the DLLs that came with the runtime next to its `.exe` |
| The package's own starter would stop: … | correct the file the starter names (for example `options.ini`) as the package's README says, then **Check again** |
| … creates cache\ before the start … not verified | run the package's own starter once (it creates the folder), or create the folder yourself, then **Check again** |
| … is a fork the launcher has no profile of | the fork starts as its own starter starts it; nothing more is needed |
| There is no leonida.exe build in d3d12\target\… | use a package that includes its build, or build it as its README says |
| PowerShell 7 (pwsh.exe), which this script needs, is not installed | install PowerShell 7, or add the VIctory `.exe` itself instead of its checkout |
| This launch script is older or newer than the launcher: its settings … are not passed | the runtime works; those settings are left out. Update the runtime or the launcher to use them |

More: [cognac_troubleshooting.md](cognac_troubleshooting.md).
