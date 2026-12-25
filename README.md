<div align="center">

# Cognac Engine

**A Windows launcher and Direct3D 12 compatibility layer for City**

[Windows x64 builds](#development) · [Quick start](#quick-start) · [Graphics profiles](#graphics-profiles) · [Development](#development) · [License](LICENSE)

![Cognac home screen showing the launch checks, graphics settings and hardware monitor](docs/img/cognac-overview.png)

</div>

Cognac brings runtime management, graphics settings and performance diagnostics into one window. The home screen shows the active City build, checks required components and reports both the internal render resolution and the final display resolution.

## Quick start

1. Use the **Cognac Desktop** setup EXE or extract the **with-runtime** ZIP into a new writable folder. Both include City. The smaller portable ZIP includes the launcher only.
2. Open `CognacLauncher.exe` from its folder. Desktop includes Electron and Python. It needs no Edge, WebView2, external browser or localhost server.
3. Choose your game directory on the Play page. Use **Versions** to install or connect another City folder if needed.
4. Open **Components** to check Direct3D 12 Agility and install the libraries for your upscaler. Review **Graphics** before starting the game.

You need Windows 10 or 11 x64, a CPU with AVX2, a Direct3D 12 GPU and your own game files. Controls depend on runtime and GPU support. The GPU selector in **My PC** guides recommendations. Windows chooses the actual game GPU.

### Desktop updates

**Versions** checks the signed release feed at startup and periodically. Automatic installation defaults to on for compatible official updates while idle. Local builds and versions installed separately from history are preserved. Rolling City back turns automatic installation off until you enable it again. Back up your settings before changing versions.

To archive an inactive build installed from history, use **Versions → Archive version**. Its files remain under `versions/Archived-…`. Add the folder to bring it back. **Forget** only clears the list entry.

A launcher update needs a signed release with `launcher.desktop = true` and an actual bundled desktop window. The release tool detects this layout. Legacy WebView2 releases are skipped. The launcher can still update a compatible City runtime independently. No game files are downloaded.

## Language

[Download City 1.4.2.4 with Launcher 1.6.7](https://github.com/tsyeyeywy-jpg/CognacEngine/releases/download/v1.6.7/Cognac-1.6.7-with-runtime-1.4.2.4-win64.zip). Its sources are in [runtime-city](runtime-city).

Desktop starts in Russian on Russian-language Windows and in English elsewhere. Use the language menu in the top bar or **Settings → Interface language** to switch between English and Russian. The launcher reloads and remembers your selection. Game language settings are independent.

## Graphics profiles

The three marks at the lower right of the Play banner switch between scenes. Cognac remembers the choice. Choose **Compare** in Console presets to see the rendering and display resolutions, VRAM guidance and the gap to the detected graphics card. Click a profile in the comparison to apply it.

![Graphics Studio showing console profiles, render scale, memory guidance and output resolution](docs/img/cognac-editor.png)

When **Link resolution and scale** is enabled, selecting a console profile applies the output resolution, render scale and 16× anisotropic filtering. Clear the checkbox before switching profiles to keep your current display settings. Frame generation is controlled separately.

| Profile | Internal render | Display output | VRAM guidance |
| --- | ---: | ---: | ---: |
| Series S | 1280 × 720 | 1920 × 1080 | 6 GiB |
| Series X | 1712 × 960 | 2560 × 1440 | 7.5 GiB |
| PS5 Pro | 2560 × 1440 | 2560 × 1440 | 12 GiB |

**PS5 Pro** is an experimental graphics preset for the Series X runtime. It adjusts geometry, shadows and effects. Cognac does not emulate PlayStation hardware.

The VRAM panel shows a planning estimate. Expand it to see recorded DXGI memory use from your last session. Actual usage varies by scene and settings.

### Example for 1080p

Choose **Series S** with **DLSS** and **Quality** on a supported GPU. At a 66.7% scale, the game renders at 1280 × 720 and outputs 1920 × 1080. Leave frame generation off when measuring base frame rates.

Changes apply on the next launch. **Undo** reverses the most recent edit. **History** lets you restore earlier settings.

## Performance reports

For a useful comparison, record the same route with identical settings, resolution and frame generation mode. Include your CPU, GPU, driver version and City build. Report median frame time and the 95th percentile alongside average FPS.

Session folders under `runtime/logs/runs/` contain `play.log` and, when frame capture is enabled, `frames.csv`. Review logs for personal paths before sharing them.

```powershell
python -I tools\analyze_frames.py "runtime\logs\runs\SESSION_FOLDER"
```

## Development

| Path | Contents |
| --- | --- |
| [launcher/desktop](launcher/desktop) | Electron window, preload and Windows entry point |
| [launcher/cognac](launcher/cognac) | UI, settings and local backend |
| [runtime-city](runtime-city) | Released City runtime, 1.4.2.4 (Rust and Direct3D 12) |
| [runtime-src](runtime-src) | Separate 1.5.0.0 runtime branch, not the released City |
| [runtime-next](runtime-next) | Experimental runtime |
| [tests](tests) | Launcher and compatibility checks |
| [tools](tools) | Packaging and session analysis |

Use 64-bit Python 3.12 or newer from python.org and Node.js with npm on Windows. Run from the project root.

```powershell
npm ci --prefix launcher/desktop
node -p "require('./launcher/desktop/node_modules/electron')"
.\CognacLauncher.bat --no-run
python -B -m unittest discover -s tests -p test_cognac_updates.py
python -B -I tools\build_release.py --desktop
.\tools\build_setup.ps1 -Archive dist\Cognac-1.7.0-win64-portable.zip
```

With a verified runtime archive, append `--city PATH\Cognac-runtime-1.4.3.1-win64.zip` to the build command. Pass the resulting `with-runtime` ZIP to the same setup script for a full installer. The build output under `dist` is replaced when rebuilding. Keep user installations outside this staging area. A development HTTP preview is available explicitly with `.\CognacLauncher.bat --no-window --no-run --port 8791`.

## Credits

- **Leonida by NotRexed and contributors** provided the foundation for the launcher.
- [LarpCity](https://github.com/larpcity/larp) and [VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA) provided the foundations for the runtime.
- [VODKA](https://github.com/skuza-oss/vodka) and related forks contributed runtime improvements and the original [PS5 Pro detail settings](runtime-src/package/tools/presets/settings-ps5-pro.ini).
- The fonts in `launcher/native/fonts` are distributed under the SIL Open Font License. See [third-party notices](THIRD-PARTY-NOTICES.txt) and [Cognac Next upstream credits](runtime-next/UPSTREAM-VODKA.txt).

## License

[GPL-3.0-or-later](LICENSE). Cognac Engine is an independent experimental project. It is not affiliated with or endorsed by Rockstar Games, Take-Two Interactive, NVIDIA, AMD, Intel, Microsoft or Sony. Trademarks belong to their respective owners.

### Cognac Desktop 1.7

The Windows build includes its own window, backend, local fonts and launcher update worker.
Click **Add to Steam** on Home to register Cognac City as a non-Steam shortcut for the active account.
If Steam is running, exit Steam completely. Leave Cognac running or open it before starting Steam again.
A queued request can be cancelled using the same button. The shortcut runs the current profile with `CognacLauncher.exe --play`. Existing shortcuts are backed up before editing.

#### Publishing Desktop builds

The stable channel checks the signed Desktop release folder in the current Windows account at startup
and on changes. It also checks the official GitHub feed for compatible Desktop and City updates.
The publisher uses a separate project key. Keep the original signing key outside the checkout and
protect its backup. Only the public key belongs in the package.

On the publishing PC, increase the launcher version in backend/common.py and the Desktop package
metadata. Build and stage a signed update for local installations with this command.

    python -B -I tools/build_release.py --desktop --publish-desktop

The publisher checks the launcher ZIP, signature key and version before atomically replacing the index.
The signed index and matching portable ZIP live together in %LOCALAPPDATA%\Cognac Desktop\Releases.
They can be distributed together to that folder on other PCs. This command does not publish on GitHub.
Keep the game, settings, City and mods outside the disposable build staging directory.
