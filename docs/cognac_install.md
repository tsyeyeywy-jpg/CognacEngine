# Cognac Launcher: installing

The portable package is one folder. It brings its own Python, so nothing else has to be installed for the launcher
itself: no Python, no Rust, no Cargo, no developer tools. It changes nothing in Windows and writes only to its
settings folder (`%APPDATA%\Leonida\cognac`) and the data folder you choose.

## What you need

- Windows 10 or 11, 64-bit.
- Your own copy of the Xbox Series build of the game (the folder with `game_scarlett_master.exe`). The launcher
  never downloads the game and never changes its files.
- A **runtime**: the program that actually starts the game. The archive
  `Cognac-<version>-with-runtime-<version>-win64.zip` brings the Cognac runtime; the launcher-only archive brings none
  (it also works with Leonida or VIctory builds and compatible forks). See [cognac_runtimes.md](cognac_runtimes.md).
- The Microsoft Edge WebView2 runtime, which Windows 11 has and Windows 10 gets with Edge. Without it the launcher
  says so and offers the old way, a page in your browser.

## Install

1. Download `Cognac-<version>-with-runtime-<version>-win64.zip` (launcher and runtime) or
   `Cognac-<version>-win64-portable.zip` (launcher only), and `SHA256SUMS.txt`, from the release page.
2. Check the download (optional but recommended), in PowerShell in the download folder:

   ```powershell
   Get-FileHash .\Cognac-*.zip -Algorithm SHA256
   ```

   The value must be the one written for that file in `SHA256SUMS.txt`.
3. Right-click the zip → **Properties** → tick **Unblock** if Windows shows it → **OK**. Then extract the whole zip
   to a folder of your choice, for example `D:\Games\Cognac`. Any drive works, and the path may contain spaces
   and non-English letters. Do not run it from inside the zip.
4. Double-click `CognacLauncher.exe`. The launcher opens in a window of its own. There is no local web server: the
   window talks to the bundled Python through a private pipe.

   Windows SmartScreen may say the app is unrecognised because the program is not code-signed: choose **More info →
   Run anyway**. `CognacLauncher.bat` starts the launcher from a console instead, as a page in your browser at an
   address on `127.0.0.1` that only this PC can reach: use it when the window does not open.

   (`runtime\bin\Cognac.exe` is the runtime, not the launcher.)

## First start

1. **Settings → Runtime**: add your runtime (**Add folder…** or **Add executable…**), or let the launcher look for
   one (**Scan a folder…**, **Scan drives**). Each runtime gets a status: *Supported*, *Partially supported* or
   *Unsupported*, with the reason and what to do. Click **Use this runtime** on the one you want.
2. **Settings → Folders**: choose the game folder (the one with `game_scarlett_master.exe`). The data folder (shader
   cache, saves, the game's settings) is `%LOCALAPPDATA%\CognacData` on a new install; choose another on a drive with
   room if you like (a shader cache can reach tens of GB). If you already have an older data folder (`LeonidaData`,
   or `%LOCALAPPDATA%\Leonida\d3d12`), the launcher keeps using it and **Installation → Data folder** offers a
   verified copy to a `CognacData` folder; the old folder stays as the rollback copy.
3. **Play**: start the game. If something stops it, the page names the stage (runtime, game, data folder, start),
   the exact error, and what to do.

The interface is in English; **Settings → Language** switches it to Russian.

## Update

The launcher looks for updates and installs them after you agree: the archive's signature and checksum are verified,
the old version is kept, and it comes back by itself if the new one does not start. By hand: extract the new version
to a new folder. Your settings, the list of runtimes and the folders are kept in `%APPDATA%\Leonida\cognac` and are
found again.

Launcher 1.3.0 was called VictoriaEngine. It offers this update like any other and is CognacEngine afterwards.

To try a new runtime beside the one you play with, see `tools\adopt_install.py`: it fills a new runtime folder with
copies of your saves, mods and settings and shares the shader cache with the old one, which stays as it is.

## Uninstall

Close the launcher and delete its folder. To remove its settings too, delete `%APPDATA%\Leonida\cognac`. The game
folder and the data folder are yours: delete them only if you want to. After a copy to `CognacData` the older folder
is still there: the launcher never deletes it.

## Package contents

| Path | What |
| --- | --- |
| `CognacLauncher.exe` | the launcher's window: starts the bundled Python with the launcher and shows its pages |
| `CognacLauncher.bat` | the launcher from a console, in your browser |
| `python\` | Python 3 for Windows (PSF License, `python\LICENSE.txt`), trimmed: no tests, no pip, no IDLE |
| `launcher\cognac\` | the launcher (server, backend, web page) |
| `tools\`, `viewer\` | helper modules the launcher reads (settings, mods, saves, report paths) |
| `runtime\` | the Cognac runtime; in the launcher-only archive an empty place for one, see `runtime\README.txt` |
| `docs\` | these documents |
| `LICENSE`, `THIRD-PARTY-NOTICES.md` | GPL-3.0-or-later; the licences of what is bundled |

Help: [cognac_troubleshooting.md](cognac_troubleshooting.md).
