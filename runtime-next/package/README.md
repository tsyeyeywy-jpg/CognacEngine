# Cognac Next — экспериментальный второй рантайм

**Это модифицированная сборка VODKA v0.7.4** (автор skuza и участники проекта,
https://github.com/skuza-oss/vodka, коммит `18b1fcf3b8c035ccab46975557cbe4fde0d71f6b`, лицензия GPL-3.0-or-later).
Всё, что умеет этот рантайм, — работа VODKA и проектов, которые она перечисляет в своих благодарностях
(`UPSTREAM-VODKA.md`, `docs\VODKA-README.md`): переписанные шейдеры, Reflex 2 Frame Warp, DLSS 5 Neural
Rendering, генерация кадров DLSS 2×–4×, Ray Reconstruction, исправления дождя и погоды. Проект Cognac добавил
только тонкий слой совместимости с лаунчером Cognac (список изменений — в `UPSTREAM-VODKA.md`).

**Статус: экспериментально. В игре эта сборка не запускалась и не проверялась**: проверены только сборка из
исходников, модульные тесты и скрипт запуска на программе-заглушке (что именно и с каким результатом — в
заметках эксперимента, `reports\notes-runtime-next.md`). Обычная установка Cognac остаётся рабочей и не меняется:
у Cognac Next своя папка, свой кэш, свои сохранения и свои логи.

**Процессор: нужен AVX2.** Программа собрана теми же флагами, что и опубликованные сборки VODKA (x86-64-v3, как
и требует сама игра); процессор она сама не проверяет и на процессоре без AVX2 завершится сразу, без сообщения.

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
| `dlss\nvngx_latewarp.dll` | библиотека NVIDIA Reflex 2 | Frame Warp: **без этого файла NVIDIA Frame Warp не работает** (в установке Cognac его нет; лаунчер импортирует его в `bin\dlss`) |
| `dlss\nvngx_dlssnr.dll` или `dlss-nr-compat\nvngx_dlssnr.dll` | модель Neural Rendering (оригинал NVIDIA или сборка openNR) | Neural Rendering (в установке Cognac этих файлов нет) |

Frame Warp в VODKA — это вызов NVIDIA NGX (функция 15) из библиотеки `nvngx_latewarp.dll`; сам рантайм готовит для
неё камеру, глубину и ввод. Файл ищется в `bin\dlss` (туда его кладёт лаунчер), в `bin\`, в `bin\streamline` и в
папке моделей драйвера `C:\ProgramData\NVIDIA\NGX\models\latewarp`.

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
анизотропия 16x, генерация кадров выключена, профиль Metro. Резкость стоит 1, а не 0.4: фильтр здесь другой, и по
замеру это примерно та же сила (см. «Чем отличается»). Всё экспериментальное **выключено**.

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
| `async_compute` | `0`/`1` (по умолчанию `0`) | собственный асинхронный compute игры, см. ниже |
| `anisotropy_all` | `off`/`on` (по умолчанию `off`) | анизотропия и для обычных трилинейных текстур, а не только там, где её включила игра (есть и в F10) |
| `texture_pace` | `off`/`on` (по умолчанию `off`) | при FPS ниже 30 текстуры становятся чёткими с той же скоростью в секунду, что на консоли (есть и в F10) |

Ключи `rr`, `rain_fix`, `nr_scale` (и `async_compute`, пока лаунчер его не знает) лаунчер при сохранении настроек
может убрать: их можно записать в `user.env` рядом с `cognac-settings.json` (`COGNAC_RR=1`, `COGNAC_RAIN_FIX=1`,
`COGNAC_NEURAL_RENDERING_SCALE=50`, `COGNAC_ASYNC_COMPUTE=1`). «Безопасный запуск» в лаунчере (или `-SafeMode`)
выключает Frame Warp, Neural Rendering и `async_compute` на один запуск, что бы ни было в настройках: Frame Warp
и Neural Rendering программа сама отказывает при `COGNAC_SAFE_MODE=1`.

### `async_compute` — асинхронный compute игры (экспериментально, не проверено в игре)

У игры одна графическая очередь и четыре compute-очереди. Рантайм исполняет их на отдельной очереди D3D12 типа
compute, но по умолчанию туда ничего не попадает: на процессоре 8 ядер / 16 потоков рантайм даёт игре 8 потоков
записи команд вместо её 5 и при этом сам выключает асинхронный compute игры, а профили ещё и пишут
`async_compute_enabled = off`. Переключатель `async_compute = 1` делает три вещи: потоков записи остаётся 5
(`COGNAC_SUBRENDER_WORKERS=5`), в настройки игры на этот запуск дописывается `async_compute_enabled = on`,
очередь compute остаётся настоящей. Цена (по исходному коду, не измерена): на три потока записи меньше, и не
ставятся разбиения фаз Lighting и phase 11 (в VODKA они держатся на перехвате, который ставится только вместе с
добавленными потоками). Если число потоков задано вручную (`COGNAC_SUBRENDER_WORKERS` в `user.env` или `-Set`)
и оно больше 5, оно сохраняется, асинхронный compute остаётся выключенным, и скрипт запуска об этом говорит.

Что реально действует, рантайм пишет одной строкой в начале лога (`async compute  on: 5 recording threads …` или
`off: …`), а раз в минуту — сколько списков команд ушло в каждую очередь (`host queues over the last 60 s … compute
N lists a frame`): ноль в compute значит, что игра своей compute-очередью не пользовалась.

Настройки самой игры каждый запуск пишутся в `data\<id игры>\settings.ini` из профиля; свои строки добавьте в
`user-settings.ini` рядом с `cognac-settings.json` — они идут последними и побеждают.

## Что рантайм пишет в начале лога о Frame Warp и Neural Rendering

В `logs\play.log`, рядом со строками `dlss  …`, есть строки `frame warp  …` и `neural  …`; лаунчер показывает их
в карточках компонентов. Они различают три состояния на старте и два более поздних:

| Строка начинается с | Значит |
|---|---|
| `not there: switched off` | функция не запрошена (или её держит выключенной безопасный запуск) |
| `not there: refused: …` | запрошена, но работать не может; дальше причина простыми словами (например, `nvngx_latewarp.dll` не найден и где его искали) |
| `available: asked for: …` | запрошена, и всё, что видно на старте, на месте |
| `available: initialised: …` | NGX создал функцию (пишется позже, один раз) |
| `available: working: …` | через неё прошёл первый кадр (пишется позже, один раз) |

Последняя строка с данным именем говорит, до чего дошёл этот запуск. Во время игры то же видно в F10 (строка
состояния у переключателя) и в расширенном F9.

## Чем отличается от стабильного рантайма (важно для сравнения)

- Анизотропная фильтрация 16x задаётся так же, как у стабильного рантайма (`COGNAC_ANISOTROPY`, ключ `af`): в VODKA
  её не было, перенесена из рантайма Cognac. Сэмплеры, зашитые в шейдеры игры, не меняются ни там, ни здесь.
- Резкость — фильтр RCAS из VODKA вместо NIS, и шкала у него своя. Во сколько раз растёт контраст мелкой фактуры при
  яркости 0,02 / 0,1 / 0,5: NIS 0.4 — 1,00 / 1,13 / 1,57, RCAS 1 — 1,59 при любой яркости, RCAS 0.4 — только 1,11.
  Поэтому здесь `sharp = 1` (это полная сила RCAS, сильнее он не бывает); 0.4 будет заметно мягче. В тёмных сценах
  картинка резче, чем у стабильного рантайма: NIS их почти не трогает. С апскейлером FSR фильтр у обоих рантаймов
  один, там число значит одно и то же.
- `logs\frames.csv` пишется так же, как у стабильного рантайма (те же 22 столбца, те же инструменты); три столбца
  памяти, которых у VODKA нет (`layer_big_kb`, `title_commit_kb`, `title_heap_kb`), остаются пустыми. Пока нужный
  пайплайн ещё собирается, VODKA чаще пропускает рисование, чем ждёт: `dropped` здесь больше, `pipeline_wait_us`
  меньше.
- Расширенная панель F9 говорит строкой `limited by`, что сейчас ограничивает частоту кадров: `GPU` (видеокарта),
  `CPU` (процессор: игра вместе с рантаймом), `the cap` (ограничение FPS), `pipelines` (сборка пайплайнов),
  `streaming`, `memory` или `mixed`, если счётчики не дают выбрать. Процент — доля последних секунд: у первых двух и у
  `mixed` это ожидание видеокарты, у остальных — время, потерянное на них. Правила и пороги взяты у стабильного
  рантайма и проверены на его записях, не на записях этого.
- Нет фильтра City Detail, `COGNAC_CITY_NATIVE_MATH`, равномерного темпа кадров (`pacing`), выбора погоды, времени
  суток и часов. Программа пишет в лог одной строкой, какие переменные запуска она не читает.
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
