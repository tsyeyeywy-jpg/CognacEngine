# Congac credits and notices

Congac 2.4.6 is a modified, integrated distribution of a Windows launcher, a direct PC runtime, a translation backend and input tools. The launcher and runtime source code is provided under [GPL-3.0-or-later](LICENSE). The [source for this build](https://github.com/tsyeyeywy-jpg/CognacEngine/tree/v2.4.6) includes build instructions. Changes made for Congac from 30 December 2026 on cover the visual identity, graphics profiles, runtime settings, performance displays, controls, Windows packaging and release updates.

## Contributors

- The launcher and integration build on the work of JohnPort and contributors ([J-BOX](https://gitlab.com/j-group9013850/J-BOX)). The Native execution path builds on [Tequila](https://github.com/recompdev/tequila) by recompdev, Marc Mas, Nero and contributors. The translator and shared formats build on LARP by the LARP City contributors.
- Both take work from [VODKA](https://git.gtahub.st/github/git.vodka.build--skuza--vodka) by skuza and contributors (v0.7.2 to v0.8.1) and from [larp-more-better](https://github.com/larp-more-better/larp-more-better) by r3d, Beer and contributors (v0.6.3 to v0.9.1), including the AVX2 texture decoder and passes of the shader translator. Both are under GPL-3.0-or-later.
- [CREDITS.md](CREDITS.md) lists every project with its authors, repository, licence and the revisions named in the source. Original copyright and license notices remain with the respective components.
- The integrated controls include work by JF, Night6767, FiveNine, meonline42, TrustNo1, nicolasferreiraxn and contributors. Refer to the [input project credits](https://github.com/tsyeyeywy-jpg/CognacEngine/blob/v2.4.6/third_party/jf-pc-native-controls/README.md#where-the-code-is-from) for component details. Prompt graphics are derived from Kenney’s Input Prompts.
- CPUI is by Chenyme and DEEIX AI. Its notices, the Apache License, and the licenses for the bundled font families are in [docs/licenses](docs/licenses).

The 2.4 updates add component management, GPU detection, graphics and performance changes. 2.4.6 starts a new player with the console's own settings, lets the game's loops and indirect dispatches run whole, and gives rays the real address of every structure. The AMD Anti-Lag 2 integration uses the [AMD SDK interface](https://github.com/GPUOpen-LibrariesAndSDKs/AntiLag2-SDK). See [its license](https://github.com/tsyeyeywy-jpg/CognacEngine/blob/v2.4.6/native/crates/tequila-pc/src/render/antilag-LICENSE.txt), included in the portable package under `native/antilag-LICENSE.txt`.

## Components

The program uses libdeflate, Opus, D3D12 Memory Allocator, NVIDIA Image Scaling and Rust crates. The [dependency index](docs/licenses/Cargo.txt) lists the Cargo packages and their license texts for the Windows target. Additional library notices are in [docs/licenses](docs/licenses).

The portable Windows package includes the unmodified D3D12Core.dll from [Microsoft.Direct3D.D3D12 1.620.2](https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.620.2). Its separate terms and redistributable file list are in the package under `docs/licenses/Direct3D`.

ANR (Apex Neural Rendering) is made by Apex Compute, which does not allow others to distribute it. Neither the portable package nor the source tree includes ANR binaries. The launcher only links to the author's page and checks the files a player imports. OptiScaler-F5 by janblade is GPL-3.0 and is not in the package either. The launcher downloads the author's own release, with its license file, when a player asks for it.

Optional vendor upscalers, game programs, title data and console firmware are supplied separately by the user. Names of third-party products belong to their respective owners. This is an independent project.
