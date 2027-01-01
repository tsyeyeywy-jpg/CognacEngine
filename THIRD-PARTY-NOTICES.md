# Congac credits and notices

Congac 2.4.0 is a modified, integrated distribution of a Windows launcher, a direct PC runtime, a translation backend and input tools. The launcher and runtime source is provided under [GPL-3.0-or-later](LICENSE). The [source for this build](https://github.com/tsyeyeywy-jpg/CognacEngine/tree/v2.4.0) includes build instructions. Changes made for Congac on 30 December 2026 cover the visual identity, graphics profiles, runtime settings, performance displays, controls, Windows packaging and release updates.

## Contributors

- The launcher and integration build on the work of JohnPort and contributors. The Native execution path builds on Tequila. The translator and shared formats build on LARP and its contributors. Original copyright and license notices remain with the respective components.
- The integrated controls include work by JF, Night6767, FiveNine, meonline42, TrustNo1, nicolasferreiraxn and contributors. Refer to the [input project credits](https://github.com/tsyeyeywy-jpg/CognacEngine/blob/v2.4.0/third_party/jf-pc-native-controls/README.md#where-the-code-is-from) for component details. Prompt graphics are derived from Kenney’s Input Prompts.
- CPUI is by Chenyme and DEEIX AI. Its notices, the Apache License, and the licenses for the bundled font families are in [docs/licenses](docs/licenses).

The 2.4.0 update adds component management, GPU detection, graphics and performance changes. The AMD Anti-Lag 2 integration uses the [AMD SDK interface](https://github.com/GPUOpen-LibrariesAndSDKs/AntiLag2-SDK). See [its license](https://github.com/tsyeyeywy-jpg/CognacEngine/blob/v2.4.0/native/crates/tequila-pc/src/render/antilag-LICENSE.txt), included in the portable package under `native/antilag-LICENSE.txt`.

## Components

The program uses libdeflate, Opus, D3D12 Memory Allocator, NVIDIA Image Scaling and Rust crates. The [dependency index](docs/licenses/Cargo.txt) lists the Cargo packages and their license texts for the Windows target. Additional library notices are in [docs/licenses](docs/licenses).

The portable Windows package includes the unmodified D3D12Core.dll from [Microsoft.Direct3D.D3D12 1.620.2](https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.620.2). Its separate terms and redistributable file list are in the package under `docs/licenses/Direct3D`.

Optional vendor upscalers, game programs, title data and console firmware are supplied separately by the user. Names of third-party products belong to their respective owners. This is an independent project.
