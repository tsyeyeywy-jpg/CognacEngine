<div align="center">

# Cognac Engine

**A Windows launcher and Direct3D 12 compatibility layer for City**

[Download for Windows x64](https://github.com/tsyeyeywy-jpg/CognacEngine/releases/latest) · [Quick start](#quick-start) · [Graphics profiles](#graphics-profiles) · [Development](#development) · [License](LICENSE)

![Cognac home screen showing the launch checks, graphics settings and hardware monitor](docs/img/cognac-overview.png)

</div>

Cognac brings runtime management, graphics settings and performance diagnostics into one window. The home screen shows the active City build, checks required components and reports both the internal render resolution and the final display resolution.

## Quick start

1. Open [Releases](https://github.com/tsyeyeywy-jpg/CognacEngine/releases/latest) and download the **with-runtime** ZIP. The setup EXE and portable launcher ZIP contain only the launcher.
2. Extract the ZIP into a new writable folder. Keep your previous installation until you have verified the update.
3. Run `CognacLauncher.exe`. If WebView2 is unavailable, open `CognacLauncher.bat` to use the browser interface.
4. In **Settings**, select your game directory. If you installed the launcher separately, also select the City folder containing `cognac-runtime.json`.
5. Open **Components** to check Direct3D 12 Agility and install the libraries for your upscaler. Check **Display** before starting the game.

You need Windows 10 or 11 x64, a CPU with AVX2, a Direct3D 12 GPU and your own game files. The project does not distribute game files. Screenshots show the development interface with sample data. Available controls depend on the installed release and runtime.

## Language

[Download City 1.4.3.1 with Launcher 1.6.8](https://github.com/tsyeyeywy-jpg/CognacEngine/releases/download/v1.6.8/Cognac-1.6.8-with-runtime-1.4.3.1-win64.zip). Its sources are in [runtime-city](runtime-city).

New installations built from main start in English. Use the language menu in the top bar or **Settings → Interface language** to switch between English and Russian. The launcher reloads and remembers your selection. Game language settings are independent.

## Graphics profiles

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
| [launcher/cognac](launcher/cognac) | UI, settings and local backend |
| [runtime-city](runtime-city) | Released City runtime, 1.4.3.1 (Rust and Direct3D 12) |
| [runtime-src](runtime-src) | Separate 1.5.0.0 runtime branch, not the released City |
| [runtime-next](runtime-next) | Experimental runtime |
| [tests](tests) | Launcher and compatibility checks |
| [tools](tools) | Packaging and session analysis |

Use Python 3.12 or newer. From the repository root, run the profile tests and start a local preview without launching the game.

```powershell
python -B -m unittest discover -s tests -p test_city_console_profiles.py
python -I launcher\cognac\server.py --no-run --no-window --port 8791
```

Open [localhost:8791](http://127.0.0.1:8791). For portable builds, see [build_release.py](tools/build_release.py) and the [runtime contribution guide](runtime-src/AGENTS.txt). The released City is built from [runtime-city](runtime-city). For an older City release, use the source archive attached to it.

## Credits

- **Leonida by NotRexed and contributors** provided the foundation for the launcher.
- [LarpCity](https://github.com/larpcity/larp) and [VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA) provided the foundations for the runtime.
- [VODKA](https://github.com/skuza-oss/vodka) and related forks contributed runtime improvements and the original [PS5 Pro detail settings](runtime-src/package/tools/presets/settings-ps5-pro.ini).
- The fonts in `launcher/native/fonts` are distributed under the SIL Open Font License. See [third-party notices](THIRD-PARTY-NOTICES.txt) and [Cognac Next upstream credits](runtime-next/UPSTREAM-VODKA.txt).

## License

[GPL-3.0-or-later](LICENSE). Cognac Engine is an independent experimental project. It is not affiliated with or endorsed by Rockstar Games, Take-Two Interactive, NVIDIA, AMD, Intel, Microsoft or Sony. Trademarks belong to their respective owners.
