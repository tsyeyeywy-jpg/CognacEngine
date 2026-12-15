# Cognac Next — экспериментальный второй рантайм

**Это модифицированная сборка VODKA v0.7.4** (автор skuza и участники проекта,
https://github.com/skuza-oss/vodka, коммит `18b1fcf3b8c035ccab46975557cbe4fde0d71f6b`, лицензия GPL-3.0-or-later).
Всё, что умеет этот рантайм, — работа VODKA и проектов, которые она перечисляет в своих благодарностях
(`UPSTREAM-VODKA.md`, `docs\VODKA-README.md`): переписанные шейдеры, Reflex 2 Frame Warp, DLSS 5 Neural
Rendering, генерация кадров DLSS 2×–4×, Ray Reconstruction, исправления дождя и погоды. Проект Cognac добавил
только тонкий слой совместимости с лаунчером Cognac (список изменений — в `UPSTREAM-VODKA.md`).

**Статус: экспериментально. В игре эта сборка не запускалась и не проверялась**: проверены только сборка из
исходников и модульные тесты (что именно и с каким результатом — в заметках эксперимента,
`reports\notes-runtime-next.md`). Обычная установка Cognac остаётся рабочей и не меняется: у Cognac Next своя
папка, свой кэш, свои сохранения и свои логи.

## Что в пакете и чего в нём нет

- `bin\Cognac.exe` — программа (имя то же, что у стабильного рантайма: профиль драйвера NVIDIA «Cognac (shader
  heap)» с 2048 МиБ подбирается по имени файла и действует и здесь; сама программа профиль не читает и не меняет).
- `bin\launch.ps1` — запуск; лаунчер вызывает его так же, как у стабильного рантайма.
- `bin\shader-replace\` — заменяющие шейдеры VODKA, собранные из исходников.
- `tools\presets\` — три профиля Cognac (Metro, City, City Clear) в именах ключей VODKA.
- `cognac-settings.json`, `cognac-runtime.json`, `cognac-features.json` — настройки и то, что рантайм объявляет.
- `LICENSE`, `UPSTREAM-VODKA.md`, `SOURCE.md`, `licenses\`, `docs\` — лицензия, чья это работа, где исходники.

**Нет** библиотек NVIDIA, AMD, Intel и Microsoft и нет файлов игры. Их нужно поставить в `bin\` самому — через
страницу «Компоненты» лаунчера или скопировав папки из своей установки Cognac (`D:\CognacEngine-3060\bin\`):

| Папка в `bin\` | Что это | Нужно для |
|---|---|---|
| `D3D12\` (`D3D12Core.dll`, `d3d12SDKLayers.dll`) | Agility SDK 1.620.2 | запуска вообще: без неё программа не создаёт устройство |
| `dlss\` (`nvngx_dlss.dll`, `nvngx_dlssd.dll`, `nvngx_dlssg.dll`) | DLSS, Ray Reconstruction, модель генерации кадров | DLSS; `nvngx_dlssd.dll` — для Ray Reconstruction |
| `streamline\` (`sl.*.dll`, `nvngx_dlssg.dll`) | NVIDIA Streamline | генерации кадров DLSS и Reflex |
| `fsr\` | AMD FidelityFX | FSR и его генерации кадров |
| `xess\` | Intel XeSS | XeSS |
| `mfg\MFGUnlocker.dll` | сторонний MFG-Unlocker | генерации кадров DLSS на RTX 20/30 (по желанию) |
| `dlss\nvngx_latewarp.dll` | NVIDIA Reflex 2 | Frame Warp (в установке Cognac этого файла нет) |
| `dlss\nvngx_dlssnr.dll` или `dlss-nr-compat\nvngx_dlssnr.dll` | модель Neural Rendering | Neural Rendering (в установке Cognac этих файлов нет) |

## Как попробовать и как вернуться

1. Скопируйте папку пакета в отдельное место, например `D:\CognacNext`. **Не** распаковывайте её поверх
   установки Cognac: `bin\launch.ps1` откажется работать с чужими `cache\` и `data\`.
2. Поставьте компоненты (таблица выше).
3. В лаунчере: Настройки → Рантайм → «Добавить папку…» → эта папка → «Использовать этот рантайм».
4. Сохранения. По умолчанию у Cognac Next свои, пустые. Чтобы продолжить свою игру, возьмите **копию**:
   `powershell -NoProfile -ExecutionPolicy Bypass -File tools\import-saves.ps1 -From D:\CognacEngine-3060`.
   Исходная установка только читается; дальше два рантайма сохраняются раздельно.
5. Первый запуск без кэша долгий: шейдеры транслируются и собираются заново (кэш стабильного рантайма не
   подходит и не используется). Сначала выполните «Подготовить» в лаунчере (это `Cognac.exe prepare-shaders`,
   игра при этом не запускается). Сколько это займёт на этом ПК — не измерено.
6. Вернуться: выберите в лаунчере прежний рантайм. Чтобы убрать Cognac Next совсем — удалите его папку. Больше
   ничего не меняется: ни реестр, ни драйвер, ни профиль NVIDIA, ни установка Cognac.

## Переключатели (`cognac-settings.json`)

Картинка по умолчанию та же, что у владельца в стабильном рантайме: 2560×1440, DLSS K, масштаб 0.667,
резкость 0.4, генерация кадров выключена, профиль Metro. Всё экспериментальное **выключено**.

| Ключ | Значения | Что делает здесь |
|---|---|---|
| `fg`, `fg_gen` | `off`/`2x`/`3x`/`4x`; `auto`/`dlss`/`fsr` | генерация кадров; `auto` — выбор рантайма (DLSS, где может, иначе FSR 2×) |
| `mfg_unlocker` | `0`/`1` | загрузить `bin\mfg\MFGUnlocker.dll` (DLSS FG на RTX 20/30) |
| `frame_warp`, `frame_warp_deg` | `0`/`1`; `1.0`…`4.0` (по умолчанию `1.9`) | Reflex 2 Frame Warp и предел сдвига в градусах |
| `neural`, `nr_scale` | `0`/`1`; `100`/`75`/`50`/`25` | DLSS 5 Neural Rendering и его рабочее разрешение в процентах |
| `rr` | `0`/`1` | DLSS Ray Reconstruction вместо Super Resolution (нужен `bin\dlss\nvngx_dlssd.dll`) |
| `weather_fix` | `0`/`1` | исправление застрявшей погоды (только сборка игры 1.0.2.1) |
| `rain_fix` | `0`/`1` | возвращает пропавший дождь в свободной игре (только 1.0.2.1) |
| `reflex` | `preset`/`off`/`on`/`boost` | NVIDIA Reflex |

Ключи `rr`, `rain_fix`, `nr_scale` лаунчер пока не знает и при сохранении настроек может убрать: их можно
записать в `user.env` рядом с `cognac-settings.json` (`COGNAC_RR=1`, `COGNAC_RAIN_FIX=1`,
`COGNAC_NEURAL_RENDERING_SCALE=50`). «Безопасный запуск» в лаунчере (или `-SafeMode`) выключает Frame Warp и
Neural Rendering на один запуск, что бы ни было в настройках: программа сама отказывает им при
`COGNAC_SAFE_MODE=1`.

Настройки самой игры каждый запуск пишутся в `data\<id игры>\settings.ini` из профиля; свои строки добавьте в
`user-settings.ini` рядом с `cognac-settings.json` — они идут последними и побеждают.

## Чем отличается от стабильного рантайма (важно для сравнения)

- **Анизотропная фильтрация 16x не задаётся**: в VODKA нет аналога `COGNAC_ANISOTROPY`, действует значение
  самой игры. Это отступление от фиксированной картинки владельца, пока такой переключатель не перенесён.
- Резкость — фильтр RCAS из VODKA вместо NIS: то же число 0.4 выглядит иначе.
- Нет `logs\frames.csv` (`COGNAC_FRAME_TIMES`), фильтра City Detail, `COGNAC_CITY_NATIVE_MATH`, равномерного
  темпа кадров (`pacing`), выбора погоды, времени суток и часов. Программа пишет в лог одной строкой, какие
  переменные запуска она не читает.
- Размер 1600×900 этому рантайму неизвестен.
- Свои кэши (`cache\`), формат другой; кэш стабильного рантайма не трогается.

---

## English summary

Cognac Next is the Cognac project's **experimental second runtime: a modified build of VODKA v0.7.4** by skuza and
contributors (GPL-3.0-or-later). Every feature is VODKA's work; the Cognac project added a thin compatibility shim
for its launcher (`UPSTREAM-VODKA.md` lists every changed file). Only the build from source and the unit tests were
checked; it has **never been started with the game**.

The package holds no NVIDIA/AMD/Intel/Microsoft library and no game file: put `D3D12\`, `dlss\`, `fsr\`,
`streamline\`, `xess\` into `bin\` with the launcher's Components page or by copying them from your Cognac
installation. Keep the package in a folder of its own; its `cache\`, `data\` and `logs\` are never shared with
the stable runtime (`bin\launch.ps1` refuses a cache or data folder it did not make). Copy your saves with
`tools\import-saves.ps1 -From <the other installation>`; the other installation is only read.

Frame Warp, Neural Rendering, Ray Reconstruction and frame generation are off by default and switched in
`cognac-settings.json` (`frame_warp`, `neural`, `rr`, `fg`); a safe start (`-SafeMode` / `COGNAC_SAFE_MODE=1`)
forces Frame Warp and Neural Rendering off. To go back, choose the previous runtime in the launcher and delete
this folder: nothing else on the PC was changed. Source and build command: `SOURCE.md`.
