# Cognac Launcher: installing

The portable package is one folder. It brings its own Python, so nothing else has to be installed for the launcher
itself: no Python, no Rust, no Cargo, no developer tools. It changes nothing in Windows and writes only to its
settings folder (`%APPDATA%\Leonida\cognac`) and the data folder you choose.

## What you need

- Windows 10 or 11, 64-bit.
- Your own copy of the Xbox Series build of the game (the folder with `game_scarlett_master.exe`). The launcher
  never downloads the game and never changes its files.
- A **runtime**: the program that actually starts the game (a Leonida or VIctory build, or a compatible fork). The
  package does not include one. See [cognac_runtimes.md](cognac_runtimes.md).

## Install

1. Download `Cognac-<version>-win64-portable.zip` and `SHA256SUMS.txt` from the release page.
2. Check the download (optional but recommended), in PowerShell in the download folder:

   ```powershell
   (Get-FileHash .\Cognac-1.2.1-win64-portable.zip -Algorithm SHA256).Hash
   ```

   The value must be the one written for that file in `SHA256SUMS.txt`.
3. Right-click the zip → **Properties** → tick **Unblock** if Windows shows it → **OK**. Then extract the whole zip
   to a folder of your choice, for example `D:\Games\Cognac`. Any drive works, and the path may contain spaces
   and non-English letters. Do not run it from inside the zip.
4. Double-click `Cognac.exe`. The launcher opens in a window of its own (Edge or Chrome in app mode, else
   your default browser) at an address on `127.0.0.1`, which only this PC can reach.

   Windows SmartScreen may say the app is unrecognised because the starter is not code-signed: choose **More info →
   Run anyway**. `CognacLauncher.bat` does the same as `Cognac.exe` and shows a console.

## First start

1. **Settings → Runtime**: add your runtime (**Add folder…** or **Add executable…**), or let the launcher look for
   one (**Scan a folder…**, **Scan drives**). Each runtime gets a status: *Supported*, *Partially supported* or
   *Unsupported*, with the reason and what to do. Click **Use this runtime** on the one you want.
2. **Settings → Folders**: choose the game folder (the one with `game_scarlett_master.exe`). Optionally choose the
   data folder (shader cache, saves; it needs a few GB) on a drive with room.
3. **Play**: start the game. If something stops it, the page names the stage (runtime, game, data folder, start),
   the exact error, and what to do.

The interface is in English; **Settings → Language** switches it to Russian.

## Update

Extract the new version to a new folder (or over the old one after closing the launcher). Your settings, the list of
runtimes and the folders are kept in `%APPDATA%\Leonida\cognac` and are found again.

## Uninstall

Close the launcher and delete its folder. To remove its settings too, delete `%APPDATA%\Leonida\cognac`. The game
folder and the data folder are yours: delete them only if you want to.

## Package contents

| Path | What |
| --- | --- |
| `Cognac.exe` | the starter: runs the bundled Python with the launcher, shows an error window if it cannot start |
| `CognacLauncher.bat` | the same from a console |
| `python\` | Python 3 for Windows (PSF License, `python\LICENSE.txt`), trimmed: no tests, no pip, no IDLE |
| `launcher\cognac\` | the launcher (server, backend, web page) |
| `tools\`, `viewer\` | helper modules the launcher reads (settings, mods, saves, report paths) |
| `runtime\` | empty: a place where a runtime may be put; see `runtime\README.txt` |
| `docs\` | these documents |
| `LICENSE`, `THIRD-PARTY-NOTICES.md` | GPL-3.0-or-later; the licences of what is bundled |

Help: [cognac_troubleshooting.md](cognac_troubleshooting.md).
