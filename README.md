# CognacEngine

Лаунчер и графический рантайм для Windows x64. Раньше проект назывался VictoriaEngine: это он же, под новым именем.

A launcher and a graphics runtime for Windows x64. Formerly VictoriaEngine; same project, new name.

**[Скачать последний релиз · Download the latest release](https://github.com/tsyeyeywy-jpg/CognacEngine/releases/latest)**

## Установка

1. На странице релиза скачайте `Cognac-<версия>-with-runtime-<версия>-win64.zip`: в нём лаунчер вместе с рантаймом.
2. Распакуйте архив в новую папку и откройте `CognacLauncher.exe`. Это обычное окно Windows: адрес `127.0.0.1` и
   браузер больше не нужны.
3. В «Настройках» укажите папку своей игры. Вложенный рантайм лаунчер найдёт сам.
4. Откройте «Компоненты» и установите Direct3D 12 Agility и библиотеку апскейлера. По умолчанию выбран NVIDIA DLSS;
   для FSR выберите его в настройках и установите AMD FidelityFX.
5. Страница «Подбор настроек» читает видеокарту, процессор, память и экран вашего ПК и предлагает профиль именно для
   него.

Игра, моды, сохранения, готовые кэши и библиотеки NVIDIA, AMD и Intel в архивы не входят.

### Обновление с VictoriaEngine

Лаунчер 1.3.0 предложит обновление сам и после него станет CognacEngine. Настройки и список рантаймов сохранятся,
сохранения и моды остаются в папке рантайма. Старые версии обновляются вручную: распакуйте новый лаунчер в отдельную
папку и выберите в нём свой рантайм.

## Installing

1. From the release page download `Cognac-<version>-with-runtime-<version>-win64.zip` (launcher and runtime).
2. Extract it to a new folder and open `CognacLauncher.exe`. It is an ordinary Windows window; there is no local web
   server and no browser any more.
3. Choose your game folder in Settings. The launcher finds the runtime in the archive by itself.
4. In Components install Direct3D 12 Agility and the library of your upscaler (NVIDIA DLSS by default, or AMD
   FidelityFX for FSR).
5. The tuning page reads your graphics card, processor, memory and display and suggests a profile for that PC.

No game files, mods, saves, ready-made caches or NVIDIA, AMD or Intel libraries are in the archives.
Launcher 1.3.0 (VictoriaEngine) offers the update by itself and becomes CognacEngine; settings are kept.

## What is in this repository

| Folder | What |
|---|---|
| [launcher/cognac](launcher/cognac) | the launcher: Python standard library and a JavaScript page |
| [launcher/native/host](launcher/native/host) | its native window, C++20 with WebView2 ([how far the C++ port is](docs/cpp-port.md)) |
| [runtime-src](runtime-src) | the runtime, Rust: a modified fork of [LarpCity](https://github.com/larpcity/larp) |
| [tools](tools) | release tools, session measurements, the A/B comparison of two runtimes |
| [tests](tests) | tests that need no game, GPU or network |
| [docs](docs) | [installing](docs/cognac_install.md), [runtimes](docs/cognac_runtimes.md), [troubleshooting](docs/cognac_troubleshooting.md), [the launcher in detail](docs/cognac_launcher.md) |

Changes by version: [CHANGELOG.md](CHANGELOG.md).

## Working on it

The launcher from the source needs Windows 10 or 11 x64 and Python 3.12 or newer: run `CognacLauncher.bat`. A preview
that starts nothing:

```powershell
python -I launcher\cognac\server.py --no-run --no-window --port 8791
```

Tests: `python -I tests\test_cognac_<area>.py`. The portable release: `python -I tools\build_release.py` (see the
file's header). The runtime: [runtime-src/README.md](runtime-src/README.md).

## Measuring a session

```powershell
python -I tools\analyze_frames.py <runtime>\logs\runs\<session>
python -I tools\compare_ab.py --a <old runtime> --b <new runtime>
```

The first prints frames per second, percentiles, 1 % and 0.1 % lows and the long frames of a recorded session; the
second starts two runtimes in turn on the same route and says which differences are larger than the spread.

## Licence and credits

GPL-3.0-or-later, see [LICENSE](LICENSE). The runtime builds on [LarpCity](https://github.com/larpcity/larp) and
VIctory; fixes adapted from [VODKA](https://github.com/skuza-oss/vodka) and other forks are named with their authors in
the commits and in the code. The launcher builds on Leonida by NotRexed and its contributors. The fonts in
`launcher/native/fonts` are under the SIL Open Font License, with their licence files beside them. The portable
release bundles Python (PSF License) and the WebView2 loader; see `THIRD-PARTY-NOTICES.md` in the release.

CognacEngine is an independent experimental project. It is not affiliated with, endorsed by or sponsored by Rockstar
Games, Take-Two Interactive, NVIDIA, AMD or Intel. The repository contains no game files or game assets.
