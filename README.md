<p align="center">
  <img src="launcher/assets/congac-icon-lowres.png" width="108" height="108" alt="Congac">
</p>

<h1 align="center">Congac</h1>

<p align="center"><strong>Windows launcher and native D3D12 runtime</strong><br>
Run a supported local title, tune graphics in game and see how each change affects frame time.</p>

<p align="center">
  <a href="https://github.com/tsyeyeywy-jpg/CognacEngine/releases/download/v2.3.0/Congac-2.3.0-win64-portable.zip"><strong>Download 2.3.0 for Windows x64</strong></a>
  &nbsp; · &nbsp; <a href="https://github.com/tsyeyeywy-jpg/CognacEngine/releases/download/v2.3.0/SHA256SUMS.txt">SHA-256</a>
  &nbsp; · &nbsp; <a href="docs/Quickstart.md#быстрый-старт">Инструкция на русском</a>
  &nbsp; · &nbsp; <a href="docs/Build.md">Build from source</a>
</p>

## One launcher, two ways to run

We rewrote the Congac launcher in Rust and integrated our direct **Native** runtime. The library, graphics profiles, controls, mod manager and updater live in one Windows app. Switch between **Native** and **Classic** from the same title card.

**Native** prepares a Windows program locally from your own supported title. Windows starts it directly in `congac_native.dll`, which handles input, audio, timing and Direct3D 12 rendering. The generated program and rendering data stay on your PC. **Classic** runs through the bundled translator and is available on systems where Native cannot start.

## First launch

1. Extract the [portable ZIP](https://github.com/tsyeyeywy-jpg/CognacEngine/releases/tag/v2.3.0) to a writable folder. Open **congac-launcher.exe**.
2. Choose **Play → + Add title** and select the executable from your local game installation.
3. Pick **Native** on supported hardware. Choose **Launch title** and let shader preparation finish. **Quick** covers gameplay, while **Full** prepares the complete set. Subsequent launches reuse the local cache.
4. Press **F9** to see frame times. Open **F10** to adjust graphics without leaving the game.

The portable build targets Windows x64, an x86-64-v3 CPU and a Direct3D 12 GPU. Native also needs compatible Resizable BAR support. The archive includes the Direct3D Agility runtime. You supply the supported game files. Optional vendor upscalers are installed separately.

## Tune while playing

| Key | What it does |
| --- | --- |
| **F9** | Cycle between the strip, compact panel, full panel and hidden display. Compare FPS, median frame time, 1% low and memory use. |
| **F10** | Open graphics. Rows identify when each change takes effect. |
| **F10 → T** | Open **Live graphics**. Select **Performance** or **Reset graphics**, then press Enter twice to confirm. |
| **Ctrl+Z / Ctrl+Y** | Undo or redo a live adjustment, including an entire profile change. |
| **F2** | Open keyboard and mouse settings when the integrated input module is active. |

**LIVE** applies a value immediately. **RESET** refreshes rendering in the current session and can briefly pause the picture. **Next start** marks an option that needs a relaunch.

The **Performance** profile caps rendering at 48 FPS, lowers draw distance and density, limits texture upgrades and disables frame generation and Ray Reconstruction. **Reset graphics** keeps the current cap, display, input and startup settings. Actual frame rates depend on the scene, hardware and cache state.

<p align="center">
  <img src="docs/live-graphics.png" width="820" alt="Congac F10 Live graphics panel showing Performance, Reset graphics, Undo and Redo">
</p>

## Updates and local files

The **Updates** tab shows the latest compatible stable Congac release. Startup checks are optional. Installation verifies the ZIP against the matching SHA-256 entry, updates program files and keeps rollback copies. User settings and saves stay in place.

| Folder or file | Contents |
| --- | --- |
| `data/` | Per-title settings and save data |
| `mods/` | Mods and their configuration |
| `cache/` | Reusable shader and pipeline data |
| `congac-config.json`, `bindings.ini` | Launcher preferences and input bindings |

## Source

- [Launcher](launcher/) · Rust desktop interface, profiles, library, mod manager and updates
- [Native runtime](native/) · Local program builder, renderer, input, sound and overlays
- [Classic translator](translator/) · Compatibility backend and replacement shaders
- [Controls](third_party/jf-pc-native-controls/) · Keyboard and mouse integration
- [Build and test](docs/Build.md) · Windows toolchain, reproducible packaging steps and diagnostics

Congac is an independent project distributed under [GPL-3.0-or-later](LICENSE). See [credits and third-party notices](THIRD-PARTY-NOTICES.md) for upstream contributions and component licenses. No game executable, title data or console firmware is distributed here.
