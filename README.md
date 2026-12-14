# VictoriaEngine

## Launcher 1.3.0

Download the [portable launcher](https://github.com/tsyeyeywy-jpg/VictoriaEngine/releases/latest). Extract the ZIP and run VictoriaEngine.exe. The launcher does not include a game or runtime. Select your existing runtime in Settings or place the full package in the launcher's runtime directory. For the City integration, select the folder containing victoria-runtime.json. Set your own game path in Settings.

The Components tab verifies nine packages with SHA-256. Installation, optional extensions and Windows changes are never automatic. The portable launcher checks for stable releases from this repository on startup. Review the version before choosing Update and restart. Older versions require one manual upgrade.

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

This repository holds the PC launcher (VICTORA Engine Launcher): a local web interface served by a small Python
server on `127.0.0.1`. It contains these parts:

- the launcher itself (`launcher/victora`), in English by default with Russian to choose in Settings
- the runtime provider: it finds, checks and remembers Leonida and VIctory runtime builds and switches between them
- the hardware probe, which reads DXGI, Direct3D 12 feature support, NVML, drives and displays
- the graphics profiles and Auto Detect & Optimize
- the installation and pipeline-cache pages
- monitoring, logs and a diagnostics report without private paths

The launcher contains no runtime. The runtime (a Leonida or VIctory build, or a compatible fork) comes from its own
project and is added in **Settings → Runtime**.

## Usage

Download the portable release (`VictoriaEngine-<version>-win64-portable.zip`) from the
[Releases](https://github.com/tsyeyeywy-jpg/VictoriaEngine/releases) page. It brings its own Python: nothing else
needs to be installed. Extract it and run `VictoriaEngine.exe`.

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
