# VictoriaEngine

## Windows x64 · Launcher 1.3.0 + City Runtime 1.3.1.5

**[Скачать VictoriaEngine с рантаймом / Download launcher + runtime](https://github.com/tsyeyeywy-jpg/VictoriaEngine/releases/download/v1.3.0/VictoriaEngine-1.3.0-with-runtime-1.3.1.5-win64.zip)**

1. Распакуйте в новую папку и откройте VictoriaEngine.exe в корне. Лаунчер найдёт вложенную папку runtime при первой установке.
2. В «Настройках» укажите папку своей игры. Если раньше выбирали другую сборку, выберите новую папку runtime.
3. Откройте «Компоненты», установите Direct3D 12 Agility и библиотеку выбранного апскейлера. По умолчанию выбран NVIDIA DLSS. Для FSR выберите его в настройках и установите AMD FidelityFX. SDL3 уже в архиве.

Игра, сторонние моды, пользовательские файлы и готовые кэши не входят. Автообновление относится только к лаунчеру.

Extract into a new directory and run the top-level VictoriaEngine.exe. Choose your game folder in Settings. If upgrading from another build, select the new runtime folder. In Components install Direct3D 12 Agility and the library for your upscaler (NVIDIA DLSS by default, or AMD FidelityFX for FSR). SDL3 is included.

- [Runtime only for an existing launcher](https://github.com/tsyeyeywy-jpg/VictoriaEngine/releases/download/v1.3.0/VictoriaEngine-runtime-1.3.1.5-win64.zip)
- [Launcher only](https://github.com/tsyeyeywy-jpg/VictoriaEngine/releases/download/v1.3.0/VictoriaEngine-1.3.0-win64-portable.zip)
- [Runtime source and build instructions](runtime-src/README.md) · [Release and checksums](https://github.com/tsyeyeywy-jpg/VictoriaEngine/releases/tag/v1.3.0)

The Components tab verifies nine packages with SHA-256. The launcher checks for updates at startup and asks before installing. Runtime upgrades are manual. Keep your existing runtime folder and saves when switching builds.

**Experimental Graphics Runtime & PC Launcher**

VictoriaEngine is an independent experimental project focused on graphics runtime development, GPU performance
optimization, hardware detection and PC game compatibility.

## Core Features

* Custom D3D12 runtime development
* GPU hardware detection
* NVIDIA RTX hardware profiles
* Shader translation and optimization
* Pipeline cache management
* GPU resource and memory management
* Texture streaming optimization
* Advanced graphics configuration
* Performance monitoring and diagnostics
* Automatic hardware-based configuration

## Supported Hardware

Development and testing targets include:

* NVIDIA GeForce RTX 20 Series
* NVIDIA GeForce RTX 30 Series
* NVIDIA GeForce RTX 40 Series
* NVIDIA GeForce RTX 50 Series

Actual compatibility depends on runtime capabilities, drivers and hardware features.

## Development Hardware

Primary development configuration:

* GPU: NVIDIA RTX 3060 12GB
* CPU: AMD Ryzen 7 5700X
* RAM: 32GB DDR4
* Storage: NVMe SSD
* OS: Windows 11

## Project Status

VictoriaEngine is under active development.
Features, hardware compatibility and performance are subject to change.

## Disclaimer

VictoriaEngine is an independent experimental project. It is not affiliated with, endorsed by, or sponsored by
Rockstar Games or Take-Two Interactive.
This repository does not include proprietary game files or game assets.

## Repository contents

The City runtime in [runtime-src](runtime-src) is a modified fork of [LarpCity](https://github.com/larpcity/larp) based on VIctory. The PC launcher serves its local interface on 127.0.0.1.

- the launcher itself (`launcher/victora`), in English by default with Russian to choose in Settings
- the runtime provider: it finds, checks and remembers Leonida and VIctory runtime builds and switches between them
- the hardware probe, which reads DXGI, Direct3D 12 feature support, NVML, drives and displays
- the graphics profiles and Auto Detect & Optimize
- the installation and pipeline-cache pages
- monitoring, logs and a diagnostics report without private paths

## Usage

The complete release includes the portable launcher, Python and the City runtime. The separate portable launcher ZIP is also used for launcher updates. It leaves your runtime in place.

- Installing: [docs/victora_install.md](docs/victora_install.md)
- Runtimes: [docs/victora_runtimes.md](docs/victora_runtimes.md)
- Troubleshooting: [docs/victora_troubleshooting.md](docs/victora_troubleshooting.md)
- The launcher in detail: [docs/victora_launcher.md](docs/victora_launcher.md),
  [launcher/victora/CONTRACT.md](launcher/victora/CONTRACT.md)

From the source (Windows 10/11 x64 with Python 3.12 or newer, the standard library only): run
`VictoraLauncher.bat`. A preview that starts nothing:

```powershell
python -I launcher\victora\server.py --no-run --no-window --port 8791
```

Tests (no game, GPU or network needed):

```powershell
python -I tests\test_victora_integration.py
python -I tests\test_victora_runtimes.py
python -I tests\test_victora_<area>.py
```

Building the portable release: `python -I tools\build_release.py` (see the file's header).

## License and credits

GPL-3.0-or-later, see [LICENSE](LICENSE). Builds on Leonida by NotRexed and its contributors. The fonts in
`launcher/native/fonts` are under the SIL Open Font License; each one's licence file is next to it. The portable
release bundles Python (PSF License); see `THIRD-PARTY-NOTICES.md` in the release.
