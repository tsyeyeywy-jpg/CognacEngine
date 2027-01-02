# Credits

CongacEngine 2.4.6 is a modified, integrated distribution. It incorporates and adapts work from the projects below. Their authors keep the credit for it. Each part that was taken over says so at its place in the source, with the project, its version or commit, and its licence. All of these projects are, like this one, under GPL-3.0-or-later unless a row says otherwise.

| Project | Authors | Repository | Licence | Revisions named in our source |
| --- | --- | --- | --- | --- |
| Tequila | recompdev, Marc Mas (Ememas07), Nero (thefrizzynero) and [contributors](https://github.com/recompdev/tequila/blob/main/ATTRIBUTION.md) | [recompdev/tequila](https://github.com/recompdev/tequila) | [GPL-3.0](https://github.com/recompdev/tequila/blob/main/LICENSE) | the native runtime as a whole; last compared with v2.0.0 (`415e0594`) |
| J-BOX | JohnPort and contributors | [j-group9013850/J-BOX](https://gitlab.com/j-group9013850/J-BOX) | see the project | the launcher and the integration |
| LARP / LARP City | LARP City contributors | `github.com/larpcity/larp` (unavailable), [read-only copy](https://git.gtahub.st/github/git.larpcity.xyz--larpcity--larp) | GPL-3.0 | the translator, the shared formats and the classic runtime; v1.3.0 and the pull requests named in the source |
| VODKA | skuza and contributors | Original locations (unavailable) — `vodka.build`, `git.gtahub.st/skuza/vodka`, `github.com/skuza-oss/vodka`, [read-only copy](https://git.gtahub.st/github/git.vodka.build--skuza--vodka) | GPL-3.0 | v0.7.2, v0.7.3, v0.7.7, v0.8.0, v0.8.1 |
| larp-more-better | r3d, Beer and [contributors](https://github.com/larp-more-better/larp-more-better/blob/main/CREDITS.md); a branch of larp-frontier by CuddlyBlanket | [larp-more-better/larp-more-better](https://github.com/larp-more-better/larp-more-better), [git.gtahub.st](https://git.gtahub.st/larp-more-better/larp-more-better) | [GPL-3.0](https://github.com/larp-more-better/larp-more-better/blob/main/LICENSE) | v0.6.3, v0.7.0 (`862f596`), v0.8.x, v0.9.1 (`8e9044a`) |

## What comes from where

### Tequila

The native runtime (`native/crates/tequila-*`), its renderer and its handwritten shader programs are built on Tequila. Adapted after 2.4.5:

- recompdev: shader programs written for GeForce RTX; 16x anisotropic filtering for the samplers inside the game's programs (after VK v0.9.2 and larp-more-better); pipeline warm-up pacing and program lookups; bounded texture uploads; buffer upload trimming; DLSS questions that do not wait for the recorded picture.
- Ranyery Coutinho: Ray Reconstruction does not take a texture the engine let go.
- kole07139 and Edward Nygma: the list of what reflection rays hit is kept in the card's memory.

Taken from Tequila v2.0.0 (`415e0594`) for 2.4.6, with the people its history and its `ATTRIBUTION.md` name:

| Part | Authors |
| --- | --- |
| Support for Apex Neural Rendering as an upscaler and Ray Reconstruction (`native/crates/tequila-anr`, `render/anr*.rs`) | aa-stdioh, merged by Marc Mas |
| Max Ray Tracing: lamps, signs and what mirrors show of the screen stay steady (`render/raw*.rs`, `raw_seen.rs`, `shaders/seen_*.hlsl`) | r3d (3DpCode) |
| Lamps mirrored in water (`render/rr_glow.rs`, `render/rr_reflections.rs`, `shaders/raw_water.hlsl`) | Betwin Zanganeh (breakwinz); lighting synchronisation after VK v0.9.2 |
| Motion of what reflections show (`render/rr_objects.rs`, `shaders/rr_objects_*.hlsl`) | recompdev and aa-stdioh, after Darner and PengVIn |
| Steady Indirect Light (`shaders/programs/34fb51b8a0312e82.compute.hlsl`) | Beer (Beer-XOF), Fidelity by 808squigg, Darner by TrustNo1, Volteone, HissingCat, pixzl, nandakoin and luoshengjin, Denny, Alfex, Betwin Zanganeh; each rule is named at its place |
| The scale of the exposure DLSS finds itself, the log of Ray Reconstruction's restarts (`render/dlss.rs`, `render/dlss_resets.rs`) | napfkuchen1 |
| The choice of FSR 3.1 (`render/fsr.rs`) | Ranyery Coutinho |
| Time limit for texture preparation per frame (`render/tex_frame_budget.rs`), power cables as wide as they are (`render/cables.rs`) | thefrizzynero, after EngineHook |
| Far and steady reflections (`engine/far_objects.rs`, `engine/steady_reflections.rs`) | thefrizzynero, Marc Mas, dd-drs, aa-stdioh |
| Seven repairs of the title (`engine/stability_fixes/`) | thefrizzynero, after EngineHook |
| Sun shadows for every pixel (`engine/sun_every_pixel.rs`) | Cobalt 1.0.5; the place was found by [Peacerabbit](https://github.com/Peacerabbit/lmb-sun-shadow-fix) |
| The frame rate scripts are told (`engine/script_rate.rs`) | Xiaohu v4.1.0, by way of Suspect 3.1.0 |
| The check of the title's code before a repair changes it (`engine/title_code.rs`) | [Suspect Native](https://github.com/DKSus17/Suspect) 3.1.1 by DKSuspect |
| The order in which the world is cleared, jobs whose object is gone (`engine/clear_order.rs`, `engine/stale_job.rs`) | thefrizzynero |
| The card stays awake behind menus, off by default (`render/cardawake.rs`) | recompdev, Ranyery Coutinho |
| How OptiScaler-F5 is set up for a start (`launcher/src/f5.rs`) | Marc Mas |

### VODKA

- The AVX2 decoder of block-compressed textures (`native/crates/larp-formats/src/bcpack/avx2.rs`, v0.8.0, with larp-more-better) and the codec around it.
- Passes of the shader translator, each marked with its version (`native/crates/larp-shader/src/emit/`, `translator/crates/larp-shader/src/emit/`).
- Runtime fixes in the classic version and the list of picture sizes.
- Forks of it that parts were taken from: [vodka-fw](https://github.com/tomk134/vodka-fw) by tomk134 (`02792df`), vodka-rdna by VGLALALA (`6b35050`, `1d86ea3`, `bbd26617`), [larp-amd](https://git.gtahub.st/iceboerg00/larp-amd) by iceboerg00 (`526e909`, `fdfe2bd`), Vodka Continued (`0c36716`).

### larp-more-better

- The same AVX2 decoder (v0.6.3 and v0.7.0).
- Passes of the shader translator (v0.6.3 to v0.9.1), among them the loop exit guards that only a diagnostics build uses, the shared-memory reductions and the ray tile sort.
- Crash guards, the page table of the shadow pages, presentation and streaming fixes in the classic version.

### LARP / LARP City

The translator, the executable loader, the file formats and the classic runtime descend from `larp`.

### J-BOX

The launcher and the way the parts are put together.

### Others named in the source

| Project | Authors | Where |
| --- | --- | --- |
| [Darner](https://git.gtahub.st/TrustNo1/Darner) (GPL-3.0) | TrustNo1 | translator passes, input, overlay and launcher parts |
| PengVIn (GPL-3.0) | PengVIn | fog, scripted routes, object pools |
| [LarpSandwich Native](https://git.gtahub.st/LarpSandwich/LarpSandwich_Native) (GPL-3.0) | MochaMishu | guards, trees, XeSS |
| EngineHook (GPL-3.0-or-later) | see its `NOTICE`: VIctory, larp, Leila | reads of a step started together |
| CNF Larp Launcher (GPL-3.0) | SASKOMANDO | launcher helpers |
| [larp-weather-fix](https://github.com/sov87/larp-weather-fix) (GPL-3.0) | sov87 | the weather cycle |
| [Larp-Universal-Rain-Fix](https://github.com/KetcappDev/Larp-Universal-Rain-Fix) | KetcappDev | rain |
| [RenoDX](https://github.com/clshortfuse/renodx) (MIT) | clshortfuse | HDR tone mapping and colour grading |

The input tools have credits of their own: [`third_party/jf-pc-native-controls`](third_party/jf-pc-native-controls/README.md#where-the-code-is-from). Other included libraries are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) and [`docs/licenses`](docs/licenses).

### Optional components that are not in the package

| Component | Authors | Licence | How it gets here |
| --- | --- | --- | --- |
| [ANR 0.2.0](https://github.com/apex-compute/ANR/releases/tag/v0.2.0) (Apex Neural Rendering) | Apex Compute | no redistribution allowed | the player downloads it from Apex Compute and imports it |
| [OptiScaler-F5 v0.1.43](https://github.com/janblade/OptiScaler-F5-DLSSNR-Multipass) | janblade, on Dagherbou's Neural Rendering fork of OptiScaler | GPL-3.0 | the launcher downloads the author's own release when asked to |

## Congac's own

- The four checkerboard shadow mask programs (`208e39fafbdf639d`, `47608b6c13152cd1`, `b53dd5baea7ac7da`, `e6ac855a4cddb16d`) are made by the translator from the game's own programs; the edit that 2.4.0 to 2.4.5 shipped as compiled files is `native/crates/larp-shader/src/emit/bitcode/shadow_mask_pairs.rs`.
- The splitter of large indirect dispatches (`native/crates/tequila-pc/shaders/parts.hlsl`).

If something of yours is here without your name, or under a wrong one, please open an issue.
