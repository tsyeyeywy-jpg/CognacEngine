<p align="center">
  <img src="launcher/assets/congac-icon-lowres.png" width="108" height="108" alt="Congac">
</p>

<h1 align="center">Congac 2.4.6</h1>

<p align="center"><strong>Windows launcher and native D3D12 runtime</strong><br>
Run a supported local title, tune graphics in game and see how each change affects frame time.</p>

<p align="center">
  <a href="https://github.com/tsyeyeywy-jpg/CognacEngine/releases/latest"><strong>Latest published build for Windows x64</strong></a>
  &nbsp; · &nbsp; <a href="https://github.com/tsyeyeywy-jpg/CognacEngine/releases/latest/download/SHA256SUMS.txt">SHA-256</a>
  &nbsp; · &nbsp; <a href="docs/Quickstart.md#быстрый-старт">Инструкция на русском</a>
  &nbsp; · &nbsp; <a href="docs/Build.md">Build from source</a>
</p>

## One launcher, two ways to run

We rewrote the Congac launcher in Rust and integrated our direct **Native** runtime. The library, graphics profiles, controls, mod manager and updater live in one Windows app. Switch between **Native** and **Classic** from the same title card.

**Native** prepares a Windows program locally from your own supported title. Windows starts it directly in `congac_native.dll`, which handles input, audio, timing and Direct3D 12 rendering. The generated program and rendering data stay on your PC. **Classic** runs through the bundled translator and is available on systems where Native cannot start.

## First launch

1. Extract the [portable ZIP](https://github.com/tsyeyeywy-jpg/CognacEngine/releases/latest) to a writable folder. Open **congac-launcher.exe**.
2. Choose **Play → + Add title** and select the executable from your local game installation.
3. Open **Components → Libraries**. Check the detected GPU, then use **Install for my GPU** to add the missing recommended libraries. You can also import verified files from a local folder.
4. Pick **Native** on supported hardware. Choose **Launch title** and let shader preparation finish. **Quick** covers gameplay, while **Full** prepares the complete set. Subsequent launches reuse the local cache.
5. Press **F9** to see frame times. Open **F10** to adjust graphics without leaving the game.

The portable build targets Windows x64, an x86-64-v3 CPU and a Direct3D 12 GPU. Native also needs compatible Resizable BAR support. The archive includes the Direct3D Agility runtime. You supply the supported game files. Optional vendor upscalers are installed separately.

## New in 2.4.6

This release addresses findings from the 2.4.5 re-audit under Gate Rubric v4. See the [gate report](docs/ACTIVITY_GATE_V4_2.4.6.md) for test results and limitations. FPS has not been measured.

- **First launch.** New installations start with Console Series S — Original at 1920×1080. Choose Series X for 3840×2160. Both profiles use the game's console settings with frame generation off. GPU-specific profiles remain optional. Updates preserve saved settings.
- **Shader loops.** Native no longer inserts iteration limits or counters. Handwritten shaders also drop the old limits.
- **Indirect dispatch.** Native splits one-dimensional workloads into batches without the previous group caps. Oversized multidimensional dispatches can still lose groups. F9 and the log report these losses.
- **Ray tracing.** Each allocated acceleration structure keeps its own GPU address even if another command list is still recording its build.
- **Shader sources.** The four previously binary-only shadow masks now use a translation pass included in the source tree.
- **[Tequila](https://github.com/recompdev/tequila) v2.0.0 (`415e0594`).** These changes have not been tested in game here.
  - Changes to Max RT reflections and indirect lighting aim to reduce flicker and trails.
  - Ray Reconstruction receives updated reflection, glass, glow and exposure inputs. Set `LARP_RR_WATER=1` to expose additional water controls in F10.
  - Streamed texture preparation has a 1 ms budget per frame.
  - Updated cable widths and per-pixel sun shadows. Console profiles retain checkerboard shadows.
  - Fixes for stale jobs and world cleanup order.
  - FSR 3.1 is selectable alongside Auto.
- **ANR 0.2.0 (experimental).** Apex Neural Rendering can be the upscaler and Ray Reconstruction. Apex Compute does not allow others to distribute it, so **Components** links to its page and imports the zip you downloaded. Its frame generation is not used.
- **OptiScaler-F5 v0.1.43 (experimental).** DLSS 5 Neural Rendering with a menu of its own, for GeForce RTX. Install it in **Components** and switch it on there. It is off by default, makes no extra frames and replaces the engine's own DLSS 5 for that start. Switching it off removes its files again.
- **Credits.** VODKA by skuza and larp-more-better are named with their repositories and revisions in [CREDITS.md](CREDITS.md), which is now in the ZIP too.

The launcher rebuilds the shader pack once after this update.

## Previous release (2.4.5)

Times below were measured on an RTX 3060 outside the game. One short run in the game averaged 13.4 FPS at native 1600x900 with ray tracing, Ray Reconstruction and openNR at 75%. It was not compared with 2.4.4 on the same route, so no FPS gain is claimed.

### New

- **PS5 Pro preset.** A third button beside Series S and Series X. It draws 2560x1440 and makes 3840x2160 with DLSS Quality, FSR or XeSS, with high ray-traced light and reflections, high textures and 150% detail distance. Ray-traced sun shadows stay at Low, because hair glows above it, so shadow maps are Medium. The game runs its Series X settings underneath, so this is a close match and not Sony's own settings. It is meant for 16 GB of video memory and has not been tested in the game yet. Series S or Series X brings your settings back.

### Improved

- **Ray Reconstruction at 1:1.** Auto now takes model F at every size when the driver has it (580.00 or newer). At 1600x900 it takes 13.3 ms instead of 14.9 and uses 83 MiB less video memory. Moving cloth and wet roads come out closer to the reference. Distant house fronts by day are slightly behind model E.
- **Sharper picture.** The Enhanced profile uses sharpening 0.1 and texture bias -0.5 to match model F. openNR at 75% has a cleaner way in and out of the model, which keeps more fine detail.
- **Faster lighting pass.** One heavy compute program takes 1.35 ms less while the camera is still, with a bit-identical result.
- **Frame pacing.** Finished frames are shown at more even intervals, and the next frame waits only for the parts of the previous one it needs.
- **First start.** New installs picked a profile by what the card can do (until 2.4.6). The preset card says what is really drawn and why Enhanced is not offered. Saved settings are kept on update.

### Fixed

- **Ray tracing structures.** A structure that could not be prepared is tried again. If that fails, it is counted under DROPPED in the F9 overlay and written to the log instead of passing as a good frame.
- **Shader loops.** Loops that state their own bound run to it instead of stopping at a fixed cap. The guard against GPU hangs stayed (removed in 2.4.6).
- **Large mesh draws.** Draws of more than 65,535 groups are split into parts that keep their group numbers.
- **Lost device.** Waits for the GPU end with an error when the device is removed. A working device is never given up on by a timeout.
- **Unreadable settings.** A launcher config that cannot be read is copied aside instead of being overwritten.

The launcher rebuilds the shader pack once after this update, and changed shaders are compiled again on the first start. See the [gate report](docs/GATE_REPORT.md) for causes, tests, known limits and the evidence still missing.

## New in 2.4.4

- **F9 overlay.** Check GPU temperature, clock speed, utilization and power draw during play when sensor readings are available.
  Set `LARP_PANEL_GPU_SENSORS=0` before launch to disable sensor polling.
- **Mouse input.** On foot, the default fire binding now captures short left clicks between input samples. Custom bindings and modifier combinations keep their own behavior.
- **Frame diagnostics.** The frame table records camera displacement and speed alongside buffer creation, texture reads and mip updates.
- **Native rendering.** This version changes frame pacing and openNR processing. The effect on RTX 3060 frame times has yet to be measured.

## New in 2.4.3

- **Radeon shader pack.** Versions before 2.4.2 built the NVIDIA shader variant for every card. On a Radeon RX 9060 XT log, AMD's compiler crashed on 15 of those shaders, which matches reports of black shadows and artifacts. The launcher now also checks the card right before **Native** starts and asks for a **Pre-build** if the pack was made for another kind of GPU.
- **Clearer logs.** The Native log names the card type the shader pack was built for. The Pre-build console counts routine ray tracing notes instead of listing them.

Radeon users coming from 2.4.1 or older need one **Full** Pre-build. The fix was checked against the complete RX 9000 shader pack, but it has not been run on Radeon hardware yet.

## New in 2.4.2

- **Ray Reconstruction overlap.** The title now leaves its compute queues while Ray Reconstruction runs beside the next frame, and a buffer wait is skipped when the program that needs it has no work.
- **Sharper textures with DLSS.** A negative texture bias no longer reads cloth and walls coarser than the upscaling ratio requires.
- **openNR picture.** Shadows keep more of their depth, and faint patches and light rims are reduced. openNR stays experimental, unsigned and off by default.
- **RTX 3060 · 900p · 25 FPS** profile. 25 FPS is a cap and a target. One beach test with RT, Ray Reconstruction and openNR averaged 23.2 FPS on an RTX 3060, with a 1% low of 19.5.
- **Updater and GPU detection.** Changes for GitHub 403 responses, AMD shader preparation and adapter detection. These have not been verified on Radeon or Arc hardware.

## AMD FSR

**Components → Your GPU** separates [FSR Upscaling 4.1.2](https://gpuopen.com/amd-fsr-upscaling/) from [FSR Frame Generation 4.0.2](https://gpuopen.com/amd-fsr-framegeneration/). Install AMD SDK 2.4.0 from Libraries. Auto lets AMD select compatible providers. After playing, use **Check again** to read the versions created in the latest Native log. A package version alone cannot confirm hardware support.

The ML upscaler supports compatible RX 6000, 7000, 9000 and selected Ryzen graphics. RTX 3060 uses FSR 3.1.6. ML frame generation targets RX 9000. Other GPUs use the compatible analytical provider when available.

## New in 2.4 · AMD, Intel and NVIDIA

**Components** brings AMD and Intel support into the launcher alongside NVIDIA. **Your GPU** shows the detected adapter, driver, dedicated memory and Native requirements. Search libraries by name or DLL, filter missing files, review the installation history and roll back a replacement.

| GPU | Native graphics options |
| --- | --- |
| AMD Radeon | FidelityFX Super Resolution (FSR), FSR frame generation and an opt-in Anti-Lag 2 driver interface. XeSS is an alternative when supported. |
| Intel Arc | XeSS Super Resolution, XeSS Frame Generation and XeLL low latency on compatible devices. |
| NVIDIA GeForce RTX | DLSS Super Resolution, Ray Reconstruction, Reflex and compatible frame generation. The DLSS 5 panel keeps the official NGX result separate from experimental openNR. |

Availability depends on the GPU, driver and installed SDK. FSR and XeSS were exercised on a GeForce RTX 3060. Radeon and Arc hardware, including Anti-Lag 2, still need on-device validation. The launcher leaves experimental modules off by default and excludes them from recommended installs.

**Components → DLSS 5** lets you choose a mode, tune model resolution and compare two runs using FPS, frame time, P95 and dedicated VRAM. On the test RTX 3060, NGX declined the signed neural model. The separately imported unsigned openNR model ran with a measurable frame-time cost. It can cause device loss. Use **Off** to disable it.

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

Congac is an independent project distributed under [GPL-3.0-or-later](LICENSE). See [credits](CREDITS.md) and [third-party notices](THIRD-PARTY-NOTICES.md) for upstream contributions and component licenses. No game executable, title data or console firmware is distributed here.
