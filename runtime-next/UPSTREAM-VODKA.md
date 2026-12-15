# Cognac Next — upstream: VODKA v0.7.4

This directory is **Cognac Next**, an experimental second runtime of the Cognac project. It is a **modified
copy of VODKA v0.7.4**. Everything this runtime can do — the shader replacements, Reflex 2 Frame Warp, DLSS 5
Neural Rendering with the openNR compatibility path, 2×/3×/4× DLSS frame generation, Ray Reconstruction, the rain
and weather fixes, the streaming and CPU work — is the work of VODKA's author and contributors and of the projects
they credit below. The Cognac project added only the small compatibility shim listed under "Files changed".

| | |
|---|---|
| Upstream repository | https://github.com/skuza-oss/vodka |
| Tag | `v0.7.4` |
| Commit | `18b1fcf3b8c035ccab46975557cbe4fde0d71f6b` ("Merge release/v0.7.4: VODKA v0.7.4", 2026-12-15 06:15:39 +0100) |
| Licence | **GPL-3.0-or-later** (`LICENSE`, unchanged). Cognac is GPL-3.0-or-later as well, so the two are compatible; this tree as a whole stays GPL-3.0-or-later. |
| Taken on | 2026-12-15, from a shallow clone of the tag |
| Copied | the whole tree except `.git/`, `.github/`, `dist/` (absent) and `launcher/` (VODKA's Tauri/Node launcher: not needed, and the only part with network code). 1020 files, each byte for byte the blob of that commit (checked by git blob id; the first commit of `runtime-next` in the Cognac repository holds exactly these, and `git diff <that commit> -- runtime-next` shows every change made since). |

"VODKA (by **skuza**) is a high-performance standalone Windows x64 fork of `larp`, an Xbox Series compatibility
layer." (`README.md`, line 5.) `README.md` and `CHANGELOG.md` in this directory are VODKA's own, unchanged.

## Licences of the parts

| Part | Licence line |
|---|---|
| The workspace (`apps/`, `crates/`, `shaders/`, `scripts/`, `linux/`, `docs/`) | `license = "GPL-3.0-or-later"` (`Cargo.toml`, `[workspace.package]`); text in `LICENSE` |
| `third-party/libdeflate-1.27` | MIT: "Copyright 2016 Eric Biggers / Copyright 2024 Google LLC" (`third-party/libdeflate-1.27/COPYING`) |
| `third-party/opus-1.5.2` | BSD-3-Clause: "Copyright 2001-2023 Xiph.Org, Skype Limited, Octasic, Jean-Marc Valin, Timothy B. Terriberry, CSIRO, Gregory Maxwell, Mark Borgerding, Erik de Castro Lopo, Mozilla, Amazon" (`third-party/opus-1.5.2/COPYING`, `AUTHORS`) |
| `crates/larp-gpu/d3d12ma` | D3D12 Memory Allocator, MIT: "Copyright (c) 2019-2026 Advanced Micro Devices, Inc." (`crates/larp-gpu/d3d12ma/LICENSE.txt`, `NOTICES.txt`) |
| `crates/larp-ultrawide` | "VI-Ultrawide v0.1.9 by outcome, built into vodka.exe from its source (commit 2368fc4)", https://github.com/outcome/VI-Ultrawide (`crates/larp-ultrawide/CREDITS.txt`; the crate's `Cargo.toml` names no licence of its own) |
| Crates from crates.io (`Cargo.lock`, unchanged) | each under its own licence; none is modified |

Notices inside source files (for example `apps/larp/src/rain.rs` lines 3-5: KetcappDev's Larp Universal Rain Fix,
MIT, by way of Enlil's and @kGierek's ports; `apps/larp/src/weather.rs` lines 4-7: sov87/larp-weather-fix,
GPL-3.0-or-later) are kept as they are.

## Credits (copied from VODKA's `README.md`, section "License and credits", lines 261-283)

> VODKA is licensed under **GPL-3.0-or-later**. Third-party source retains its upstream notices. Publish each binary release alongside equivalent access to the complete corresponding source for that exact build at no additional charge, including its build scripts, shader sources, and launcher sources when applicable. See [LICENSE](LICENSE) and [GPLv3 section 6](https://www.gnu.org/licenses/gpl-3.0.html#section6).
>
> - **VIctory**, by Marvisak and contributors, provides the original Xbox Series compatibility layer. [VIctory](https://github.com/Marvisak/VIctory).
> - **XCL**, by ivall and contributors, served as a reference for title behavior. The resulting fixes were written in VIctory's code. [XCL](https://github.com/ivall/xcl).
> - **[@frizzynero](https://github.com/nerofrizzy)** (GitHub nerofrizzy) contributed the ideas and implementation behind the shader cache write fallback and opt-in sun-shadow tile packing adapted from [Whiskey v0.1.1](https://github.com/nerofrizzy/Whiskey/releases/tag/v0.1.1).
> - **[oVolkra](https://github.com/skuza-oss/vodka/pull/991)** corrected the layout of 3D texture mip levels across depth blocks in VODKA and [LarpCity](https://github.com/larpcity/larp/pull/4123).
> - **[wh0am-i](https://github.com/skuza-oss/vodka/pull/1314)** contributed the design for retaining warm pipeline lists across configurations.
> - **[borxR](https://github.com/skuza-oss/vodka/pull/1324)** contributed save read size checks.
> - **[YCX81](https://github.com/skuza-oss/vodka/pull/1327)** contributed launcher diagnostics for fatal missing imports.
> - **[CreativeNa](https://github.com/skuza-oss/vodka/issues/1323)** reported a compiler compatibility problem in two replacement shaders.
> - **[VGLALALA](https://github.com/VGLALALA/vodka-rdna/pull/63)** identified five pixel shaders for the optional Radeon discard workaround.
> - **[geektechniquestudios](https://github.com/larpcity/larp/pull/2998)** developed the fog tile bounds fix, ported to VODKA by **[rinsrevenge](https://github.com/skuza-oss/vodka/pull/404)**.
> - **Darner**, by TrustNo1 and contributors, provided mouse and keyboard bindings, 1:1 mouse look, map and menu hooks, and post-processing shader/hook strips (`depth_of_field`, `vignette`, `aim_vignette`, `dark_edges`, originally by way of VIda and ZiZc3's VI-Patch) ported from `v2026.12.04.01`. Darner also provided the benchmark baseline. [Darner](https://git.gtahub.st/TrustNo1/Darner).
> - **larp (CNF build)** and its contributors provided the direct source base for this fork. [CNF-larp-GTA-6](https://github.com/roystonfernz21/CNF-larp-GTA-6).
> - **Community Enhanced larp** (`gamingwithhomie/larp`) and its contributors provided several ported correctness, stability, performance, and screen-effect toggles (save recovery, indirect-record validation, BC7 dictionary decoding, GPU buffer sync/readback, `Wait32BitValueX` mask, Chapter 1 hang fix, upload deduplication, VRAM/RT/query optimizations, and PR #591 screen-effect wiring). [gamingwithhomie/larp](https://github.com/gamingwithhomie/larp).
> - **VI-Ultrawide**, by outcome, provides ultrawide and any-resolution support with a scaled HUD (v0.1.9, built in as `crates/larp-ultrawide`). [outcome/VI-Ultrawide](https://github.com/outcome/VI-Ultrawide).
> - **Universal MFG-Unlocker** (`dashdogy/MFG-Unlocker`), downloaded on demand with pinned SHA-256 verification by the launcher and `scripts/get-runtimes.ps1`, unlocks native Streamline DLSS Frame Generation on RTX 20/30/40 GPUs. [dashdogy/MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker).
> - **OceanDrive**, by SpaYco and contributors (GPL-3.0), provided async depth-tested geometry / depth-only / shadow / quad-mask PSO compilation, slow PSO stall diagnostics, Series S native TAAU upscaler fallback, and automatic NVIDIA shader-heap profile setup. [OceanDrive](https://oceanport.site/SpaYco/OceanDrive).
> - **Upstream `larpcity/larp`** contributors (GPL-3.0-or-later) provided dozens of ported CPU/GPU/DXR/shader/correctness improvements integrated across `v0.3.0`–`v0.4.0` (including `#930`, `#1017`, `#1092`, `#1127`, `#1140`, `#1400`, `#1403`, `#1418`, `#1432`, `#1436`, `#1437`, `#1444`, `#1447`, `#1459`, `#1465`, `#1477`, `#1526`, `#1549`, `#1585`, `#1640`, `#1679`, `#1684`, `#1700`, `#1712`, `#1713`, `#1716`, `#1717`, `#1719`, `#1735`, `#1755`, `#1769`, `#1774`, `#1818`, `#1820`, `#1837`, `#1860`, `#1864`, `#1874`, `#1965`, `#2458`, `#3096`, `#3121`, `#3145`, `#3251`, `#3531`). [larpcity/larp](https://github.com/larpcity/larp).
> - **GIMZZY** (`GimzzyLarpSrcV3.0.0`, GPL-3.0-or-later) provided the audio crackling fix suite (MMCSS `"Pro Audio"` + `THREAD_PRIORITY_TIME_CRITICAL`, x86_64 MXCSR FTZ+DAZ denormal flushing, 60 ms XMA decoded-ahead lead buffer, pooled XMA/Opus buffers, non-blocking refill, 50 ms dry-hold), RAM/VRAM leak & settle-hitch cures (`drivercache` NVIDIA DXCache working-set trimmer, `sweepfree`, `cardwait`, placed-view shape ring & descriptor normalization), GPU overlap/RT improvements (`sendprep`, `placeline`, `cullfirst`, `LARP_RT_FAST_TRACE`), and `larp-shader` passes (`meshexact`, `interphigh`, `f16native`).
> - **DropItLikeItsHot** (`RicerBoy/DropItLikeItsHot`, GPL-3.0-or-later), **MiniXS** (`Androtim/MiniXS`, GPL-3.0-or-later), and **Boxon** (`CaullenOmdahl/Boxon`, GPL-3.0-or-later) provided `LARP_FILLED_LEVELS` (`#764`), the `descriptor::remake` / `with_host_or_pending` fixes (`#469`/`#471`), 64-way address-striped `watch.rs` + 4 KiB dirty tracking + 2 MiB `cold_skip` + hybrid `frame.rs` spin-sleep + dynamic MMCSS `"Games"` worker boost (`MiniXS #482`).

`README.md` line 234 also credits: "Scheduling, pipeline retention and long-frame diagnostics incorporate work from
[recompdev/Tequila v0.1.0](https://github.com/recompdev/tequila/tree/b1bafc74a939a183e36f98b175cb277c15a50b1f) under
the GNU GPL." Further credits stand in `CHANGELOG.md` and in the headers of the source files they concern.

## Files changed by the Cognac project (2026-12-15)

Every other file is VODKA's, unchanged. No name, credit or licence text of VODKA was removed; `vodka` stays a
binary target, so VODKA's own tests and scripts work as before.

| File | Change | Reason |
|---|---|---|
| `UPSTREAM-VODKA.md` | new | this statement |
| `.gitattributes` | new (`* -text`) | every checkout of the Cognac repository gets the same bytes as VODKA's repository holds (LF), whatever `core.autocrlf` says: HLSL and Rust sources are compiled into the program as text and hashed for the shader cache |
| `apps/larp/Cargo.toml` | second `[[bin]]`, `Cognac`, from the same `src/main.rs` | the Cognac launcher starts `bin\Cognac.exe`, and the owner's NVIDIA driver profile ("Cognac (shader heap)", 2048 MiB) is matched by that file name |
| `apps/larp/src/main.rs` | `mod cognac;`, `cognac::adopt()` after the allocator's defaults and before the log is opened, `cognac.log()` after VODKA's own build line | the launch contract below; one line naming the build |
| `apps/larp/src/cognac.rs` | new | `COGNAC_<X>` / `VICTORIA_<X>` read as `LARP_<X>` unless that is set; names and values that differ translated (`CONTROLS=pad` → `LARP_MNK=0`, `MFG_UNLOCKER=1` → the DLL's path, `FRAME_GENERATOR=auto/mvfg`, `REFLEX=preset`, `PRELOAD`, `ASYNC_COMPUTE`); 27 contract names VODKA has no reader for are not forwarded; `COGNAC_SAFE_MODE`; the line "Cognac build: Cognac Next (experimental) — based on VODKA v0.7.4 18b1fcf"; `start_lines()`, the lines of the log's header the Cognac launcher reads (`Cognac build`, `gpu`, `async compute`, `frame warp`, `neural`); unit tests |
| `apps/larp/src/run.rs` | two calls: `cognac::upscaler_hooked()` where the title's upscaler pick is detoured, `cognac::start_lines()` once the host device is there | those header lines |
| `apps/larp/src/subrender.rs` | two calls: `cognac::recording_threads(n)` where added recording threads are placed, `cognac::async_compute_turned_off()` behind VODKA's patch of the title's switch | the header's `async compute` line says what is in force; nothing of VODKA's behaviour changes |
| `apps/larp/build.rs` | `cognac_version_resource()` (outside the sections VODKA's cache-compatibility test pins) | the Windows version resource of `Cognac.exe` |
| `apps/larp/cognac-next.rc` | new | that resource: product name `Cognac`, description "Cognac Next (experimental, modified build of VODKA v0.7.4)" |
| `crates/larp-gpu/src/lib.rs` | `pub mod cognac;` | the module below |
| `crates/larp-gpu/src/cognac.rs` | new | two process-wide switches the entry point sets (safe mode; the driver profile left alone); the header's `gpu` line in the form of the Cognac runtime's; the header's lines on Frame Warp and Neural Rendering (`not there: switched off`, `not there: refused: …`, `available: asked for: …`, and later `available: initialised: …`, `available: working: …`); once a minute, at INFO, the lists sent to the two host queues; unit tests |
| `crates/larp-gpu/src/framewarp.rs` | `allowed()`, used first in `set_mode` (the one writer of the mode); a status line in safe mode; `latewarp_folders()` taken out of `latewarp_dll_path()` unchanged, with the driver's folder as a constant; four calls of `cognac::frame_warp_stage` (NGX feature 15 made, refused, no parameter block, first frame warped); one unit test | `COGNAC_SAFE_MODE=1` keeps Reflex 2 Frame Warp off whatever settings.ini or F10 ask; the header says where `nvngx_latewarp.dll` was looked for and how far the feature got |
| `crates/larp-gpu/src/dlss/nr.rs` | `allowed()`, used first in `ask` (the one place a request is taken); a status line in safe mode; `checked_at_start()`; three calls of `cognac::neural_stage` (given up, feature made, first frame evaluated); one unit test | `COGNAC_SAFE_MODE=1` keeps DLSS Neural Rendering off likewise; where it is asked for, VODKA's runtime check of the first present is made at the start, so the header has its answer (the answer is kept, the first present gets the same one) |
| `crates/larp-gpu/src/dlss/nr/runtime.rs` | `route()` beside `check()` | that check's answer with the selected runtime in words |
| `crates/larp-gpu/src/host.rs` | `Host::cognac_card()`; `cognac::sent(queue, lists)` at the two places a title submission's lists go to a host queue; `cognac::second(frames)` beside the frame line's count | the `gpu` line; the minute's line of the host queues, the one figure in a release log by which the title's asynchronous compute is seen to work (VODKA's own are debug lines or need `LARP_CARD_TIMES`) |
| `crates/larp-hle/src/settings.rs` | `written_of(key)` | the title option `async_compute_enabled` as this run writes it, for the header's line |
| `build-next.ps1` | new | the release build with the flags of VODKA's published builds (see "Building") |
| `package-next.py` | new | stages the runtime package (the shape of the stable Cognac runtime's) from a finished build; writes `BUILD.txt`, `SOURCE.md`, `tools/cognac-shaders.json`, `SHA256SUMS.txt`; reads files only |
| `package/tests/test-launch.ps1` | new | starts `bin\launch.ps1` and `tools\import-saves.ps1` against a dummy program and a dummy game folder and checks what each start passes; the runtime and the game are never started by it |
| `package/bin/launch.ps1` | new | the package's launch script, in the shape of the stable package's `bin\launch.ps1`: the same switches and `cognac-settings.json`, its own `cache\`, `data\`, `logs\` (another runtime's are refused), the title's options and the settings-only switches written to VODKA's `settings.ini`, `-WarmCache` as `prepare-shaders` |
| `package/cognac-runtime.json`, `package/cognac-features.json`, `package/cognac-settings.json` | new | the manifest the Cognac launcher recognises a runtime by (byte for byte the stable package's), what this runtime can do, and the default settings (everything experimental off; `sharp` is 1, VODKA's RCAS at its full lobe, which by measurement is about what NIS at 0.4, the stable package's, does) |
| `package/tools/presets/*.ini` | new | the Cognac profiles' title options in VODKA's key names (written by `package-next.py --presets`); the sharpening strength 0.4 of two of them becomes 1 for the same reason |
| `crates/larp-gpu/src/sharpen.rs`, `crates/larp-hle/src/settings.rs` | one unit test each | what a strength of VODKA's RCAS does to a faint texture, and that the package's strengths reach the filter as they are; the filter is unchanged |
| `package/tools/import-saves.ps1` | new | takes a copy of saves from another installation, which is only read |
| `package/README.md` | new | what the package is (a modified build of VODKA v0.7.4), how to try it and how to go back |
| `crates/larp-gpu/src/nvprofile.rs` | an early return in `ensure()` unless `COGNAC_NVPROFILE=write` | VODKA adds bit `0x40000000` to driver setting `0x001ABC0F` of the profile matched by the program's name. For `Cognac.exe` that is the Cognac launcher's own profile, which holds the heap as a size (`0x80000000`); the sum `0xC0000000` would change the driver settings of the stable Cognac runtime too |

### Ported from the Cognac runtime (2026-12-15)

Code of the Cognac runtime (the Cognac project's other fork of larp, GPL-3.0-or-later) put into this tree, each with
its own comments. All of it is off unless asked for, except where the table says otherwise.

| File | Change | Reason |
|---|---|---|
| `crates/larp-gpu/src/frametimes.rs` | new, after the Cognac runtime's file of that name | `logs\frames.csv`, one line per present (`COGNAC_FRAME_TIMES` / `LARP_FRAME_TIMES` names the file; off unless it does): the same 22 columns in the same order, read by the same tools. Figures come from VODKA's own per-frame statistics (the hitch counters of `host.rs`); `layer_big_kb`, `title_commit_kb` and `title_heap_kb` have no counterpart here and stay empty |
| `crates/larp-gpu/src/host.rs`, `draw.rs`, `pipeline.rs`, `pipeline/make.rs`, `watch.rs`, `hostmem.rs`, `lib.rs`; `apps/larp/src/hooks.rs` | the counters those lines need, each a relaxed addition | the waits for a pipeline are timed where the hitch line already timed its longest ones, so that line's `pso_wait_ms` now has the short waits too |
| `crates/larp-gpu/src/sampler.rs` | `finish()` and what it needs, after the Cognac runtime's file of that name (VODKA's lines and its test kept) | the options `anisotropy` (`COGNAC_ANISOTROPY` / `LARP_ANISOTROPY`: `game`, `8x`, `16x`) and `anisotropy_all` (`settings.ini` only): the title's heap samplers get at least that anisotropy. Unset, every sampler is the title's; one line of the log counts them by kind. The package asks for 16x |
| `crates/larp-gpu/src/descriptor/host.rs` | `sampler::finish()` after `mip_bias::adjust` at the two places a title's heap sampler is made | the layer's own samplers and the static samplers of root signatures are left alone |
| `crates/larp-game/src/settings.rs`, `crates/larp-hle/src/settings.rs` | the two options' rows, readers and status lines; `sampler::frame_passed()` in `asking` | `settings.ini` and F10 |
| `crates/larp-hle/src/settings/pace.rs` (new), `crates/larp-hle/src/settings.rs`, `crates/larp-game/src/settings.rs` | the option `texture_pace` (`settings.ini` and F10; off) | after the Cognac runtime's commit cebbba4: how many textures already read the title puts in place a frame (its setting `max_tex_upgrades_per_frame`) follows the frame time, so that as many come a second at 20 FPS as at the console's 30. VODKA's `LARP_ADAPTIVE_MIP_LIMITS` is another thing: how many are asked for a frame |
| `crates/larp-gpu/src/pipeline/manifest.rs` | `LARP_FRAME_TIMES`, `LARP_ANISOTROPY`, `LARP_SHARPENING`, `LARP_SHARPENER`, `LARP_INPUT_LIVE` and `LARP_TURN_LIMIT` are knobs of the run | none reaches a pipeline's description: the warm manifest is kept |
| `crates/larp-hle/src/modules/gameinput/script.rs`, `crates/larp-hle/src/modules/gameinput.rs` | the live input file, after the Cognac runtime's file of that name | `COGNAC_INPUT_LIVE` / `LARP_INPUT_LIVE` names a file whose lines appended after the start are steps of the scripted pad: the camera driver of the repository's `tools/release_gate.py`. Off unless named |
| `crates/larp-gpu/src/overlay/limit.rs` (new), `overlay/perf.rs`, `overlay.rs`; `host.rs`, `frame.rs`, `frametimes.rs`, `lib.rs`; `crates/larp-hle/src/modules/dstorage.rs`, `apps/larp/src/hooks.rs` | the F9 panel's row "limited by", after the Cognac runtime's commit 1a9d8f6 | the expanded panel names what sets the frame rate (GPU, CPU, the cap, pipelines, streaming, memory, or mixed where the figures do not tell) with the time that says so. The waits are VODKA's own hitch counters; new are the title's sleep at the frame clock and at a full streaming queue. Where the card's clock has no thread to watch it, the busy share is unknown instead of 100% |
| `crates/larp-gpu/src/dlss.rs` | the line on the title's first upscaler dispatch is logged at INFO | a release build's log then tells the size rendered and the size shown, by which the tools see that two sessions had one picture |
| `apps/larp/src/cognac.rs` | `FRAME_TIMES`, `ANISOTROPY` and `INPUT_LIVE` taken out of `UNREAD`, `FAST_SHADERS` put into it; `CAPTURE_FULL` read as `LARP_CAPTURE_FULLRES`, an off word for it or `CAPTURE_WORLD` as not set | the first three have a reader now; VODKA takes any value of the captures' variables as on |
| `package/cognac-features.json`, `package/bin/launch.ps1` | the features `anisotropy-all` and `texture-pace`; the keys `anisotropy_all` and `texture_pace` of `cognac-settings.json` written as lines of `settings.ini` | the Cognac launcher offers the two options under the names the stable package has; off |

## Building

`rust-toolchain.toml` pins Rust 1.98.1 (x86_64-pc-windows-msvc). With Visual Studio Build Tools (C++ x64) and the
Windows SDK (its `dxc.exe` and `rc.exe`), one script builds the program:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File build-next.ps1      # in runtime-next\
python -I -X utf8 package-next.py --out <new folder>                    # the package
```

`build-next.ps1` uses the compiler flags of VODKA's own published builds (`scripts/build-release.ps1`, lines
271-280): `-C target-cpu=x86-64-v3`, fat link-time optimisation (`CARGO_PROFILE_RELEASE_LTO=fat`) and one codegen
unit (`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`), with `cargo build --locked --release -p larp --bin Cognac`. It adds
the two `--remap-path-prefix` flags of the stable runtime's `runtime-src/build-city.ps1`, so that no folder of the
builder's user is named in the program, and checks the finished program for that, for its build id and for the
mark `VODKA-CPU:x86-64-v3;`. `package-next.py` refuses a program without that mark or with such a folder in it.

An x86-64-v3 program needs a CPU with AVX2, BMI1/2, FMA, F16C, LZCNT and MOVBE (VODKA's `README.md` line 19:
"an x86-64-v3 CPU with AVX2"). The program does not check the CPU itself: VODKA's own launcher reads the mark
before it starts a program on an older CPU (`apps/larp/src/main.rs`, lines 261-276), and that launcher is not part
of this tree. On a CPU without AVX2 the program ends at once with an illegal-instruction fault and no message.

The program is `target\release\Cognac.exe`; the compiled replacement shaders are `target\shader-replace\` (and a
copy in `target\release\shader-replace\`), to be kept in `shader-replace\` beside the program.
