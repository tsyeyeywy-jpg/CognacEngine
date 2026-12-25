"""Cognac Launcher backend: the switches of the Cognac runtime in ONE table: feature -> settings key
(cognac-settings.json) -> environment variable or line of the title's options file. Not a module of common.MODULES:
backend/runtimes.py (the settings and the launch command), tuning.py, components.py and the tests load it by path.

    OPTIONAL    the switches a runtime package may or may not have. Each is OFF by default and OPTIONAL in the
                settings file (a file without the key starts exactly as before). A row that `needs` a feature works
                only when the active runtime declares it in cognac-features.json beside cognac-runtime.json
                ({"format": 1, "features": [...]}; a missing or broken file declares none); a value that needs a
                feature of its own (`value_needs`: fg 3x needs "fg-3x") likewise. Nothing the runtime does not
                declare is ever passed to it. Kinds:
                  flag    "0"/"1": the variable is set to 1 when on
                  choice  the value is passed in the variable as written
                  line    `option = value` appended to the copy of the profile's options file
                          (data\\7952987A\\settings-ab.ini), only when the key is in the settings file
                  lines   "0"/"1": fixed option lines appended when on
    BASE        the settings every Cognac package has, with the variable bin\\launch.ps1 itself makes of each: used
                to say what a start will set (the launch check), never to set it.
    ps1_block() the OPTIONAL rows as the PowerShell table bin\\launch.ps1 reads (between its `cognac-features`
                marks): the shipped script holds exactly this text, and a test keeps the two together, so a name is
                changed here and nowhere else.  `python -I launcher\\cognac\\backend\\features.py` prints it.

Rules kept here as well: FSR makes one generated frame (2x); "auto" is FSR for 2x and MVFG above; Frame Warp goes
with DLSS Super Resolution, with DLSS frame generation only when the runtime declares "frame-warp-with-dlss-fg",
with FSR or XeSS frame generation never. "Безопасный запуск" (safe=True) leaves the experimental rows out for one
start, takes Metro for Metro+ (whose options file turns them on by itself) and sets COGNAC_SAFE_MODE=1; it writes
nothing.
The texts are Russian, as the Cognac pages are. Standard library only.
"""
from __future__ import annotations

import json
import os
import re

SAFE_ENV = "COGNAC_SAFE_MODE"
MARK_BEGIN = "# >>> cognac-features"
MARK_END = "# <<< cognac-features"
FEATURES_FILE = "cognac-features.json"
WARP_DEGREES = tuple(f"{n / 10:.1f}" for n in range(10, 41))       # 1.0 .. 4.0, a tenth apart
HIGH_MULTIPLIERS = ("3x", "4x", "5x", "6x")


def _row(key: str, kind: str, values: tuple, default: str, label: str, hint: str, group: str, *, env: str = "",
         option: str = "", lines: tuple = (), section: str = "picture", emit: str = "on", needs: tuple = (),
         value_needs: dict | None = None, with_key: str = "", files: tuple = (), experimental: bool = False,
         required: bool = False, number: tuple | None = None, profiles: dict | None = None,
         soft: tuple = (), wants: tuple = ()) -> dict:
    return {"key": key, "kind": kind, "values": tuple(values), "default": default, "label": label, "hint": hint,
            "group": group, "env": env, "option": option, "lines": tuple(lines), "section": section, "emit": emit,
            "needs": tuple(needs), "value_needs": dict(value_needs or {}), "with_key": with_key,
            "files": tuple(files), "experimental": experimental, "required": required, "number": number,
            "profiles": dict(profiles or {}), "soft": tuple(soft), "wants": tuple(wants)}


# key          the name in cognac-settings.json
# env          the variable Cognac.exe reads (kinds flag and choice)
# option       the key of the title's options file (kind line); lines: the fixed lines of kind lines
# section      the section of the options file the appended lines go under (the layer reads a key in any section;
#              its own menu writes picture rows under [picture], the title's untested ones under [untested])
# values       what the key may hold; default: what it is without the key
# emit         on: only when not the default | always: at every start
# needs        the runtime must declare one of these features (() = every Cognac runtime has the switch)
# value_needs  {value: feature} for values that need a feature of their own
# with_key     passed only while that other key is on (not its default)
# files        one of these files under bin\ must be there, else the switch is not passed (a component)
# profiles     {profile: value} the key has under that profile when the settings file does not hold it
# soft         (variable, value) pairs a flag also sets when on, unless the player set that variable himself
#              (user.env, user.ps1 or his own -Set): then his value stays, with a warning
# wants        files under bin\ the runtime looks for by itself, elsewhere too (the driver's own folder): when none is
#              in the package the page says so, and the switch stays the player's to try (launcher only)
# experimental left out by "Безопасный запуск"
# A flag may carry `lines` too: appended to the options file while it is on.
OPTIONAL = (
    # ---------------------------------------------------------------- picture
    _row("detail", "flag", ("0", "1"), "0", "Фильтр City Detail вместо резкости NIS (старое поведение)",
         "Заменяет выбранную резкость фильтром City Detail: он почти не повышает резкость и приглушает мелкие "
         "яркие блики. Пока он включён, ползунок резкости почти не влияет на картинку.",
         "picture", env="COGNAC_CITY_DETAIL"),
    _row("upscaler_sharpener", "line", ("nis", "rcas"), "nis", "Фильтр резкости DLSS",
         "NIS (как раньше) почти не трогает тёмные сцены; RCAS повышает резкость одинаково при любой яркости. "
         "В игре переключается в меню F10 — так удобно сравнить.",
         "picture", option="upscaler_sharpener", needs=("sharpener-rcas",)),
    _row("dlss_reactive_mask", "line", ("off", "on"), "off", "Маска реактивности для DLSS",
         "Передаёт DLSS маску, которую игра даёт своему апскейлеру: меньше шлейфов за частицами, стеклом и водой. "
         "Переключается в F10.",
         "picture", option="dlss_reactive_mask", needs=("dlss-reactive-mask",), experimental=True),
    _row("anisotropy_all", "line", ("off", "on"), "off", "Анизотропная фильтрация для всех поверхностей",
         "Включает анизотропную фильтрацию и для обычных трилинейных текстур (дороги и стены под углом), а не "
         "только там, где её включила игра. Действует со следующего запуска.",
         "picture", option="anisotropy_all", needs=("anisotropy-all",), experimental=True),
    _row("texture_detail", "choice", ("0", "1", "2"), "0", "Детализация текстур",
         "Подгружаемые текстуры на один или два уровня грубее: каждый уровень снимает около трёх четвертей "
         "памяти ближних текстур. Для карты, у которой видеопамять заполняется.",
         "picture", env="COGNAC_TEXTURE_DETAIL", emit="always"),
    _row("texture_pace", "line", ("off", "on"), "off", "Темп подгрузки текстур как на консоли",
         "Когда FPS ниже 30, игра улучшает меньше текстур в секунду, чем на консоли, и они дольше остаются "
         "мутными в поездке. Переключатель держит консольный темп. Переключается в F10.",
         "picture", option="texture_pace", needs=("texture-pace",), experimental=True),
    _row("native_math", "choice", ("1", "0"), "1", "Точная математика шейдеров освещения",
         "Включено по умолчанию. Выключите, если в тенях видны квадратные блоки: первый запуск после "
         "переключения заново соберёт около 18 шейдеров.",
         "picture", env="COGNAC_CITY_NATIVE_MATH"),
    _row("shadow_blocks_fix", "lines", ("0", "1"), "0", "Обход квадратов в тенях солнца (NVIDIA)",
         "Ставит три параметра игры, которые убирают крупные квадраты в тенях на освещённых солнцем "
         "поверхностях: экранные тени солнца выключены, трассированные тени солнца и мягкие тени на «low».",
         "picture", section="untested",
         lines=("directional_screen_space_shadow_quality = 0", "rt_directional_shadows = low",
                "shadow_soft_shadows = low")),
    _row("fast_shaders", "flag", ("0", "1"), "0", "Быстрые шейдеры (эксперимент)",
         "Второй набор заменённых шейдеров игры. Первый запуск после переключения заново собирает пайплайны "
         "заменённых шейдеров.",
         "picture", env="COGNAC_FAST_SHADERS", needs=("fast-shaders",), profiles={"metro-plus": "1"},
         experimental=True),
    # ---------------------------------------------------------------- frames and latency
    _row("reflex", "choice", ("preset", "off", "on", "boost"), "preset", "NVIDIA Reflex (низкая задержка)",
         "Обычный Reflex Low Latency: драйвер начинает кадр игры как можно позже, и управление отзывается "
         "быстрее. «Как в профиле» оставляет значение файла профиля (во всех профилях Cognac — выключен). "
         "Это не Reflex 2 Frame Warp: тот переключатель отдельный.",
         "frames", env="COGNAC_REFLEX", needs=("reflex",)),
    _row("fg", "choice", ("off", "2x", "3x", "4x", "5x", "6x"), "off", "Генерация кадров",
         "Вставляет кадры между кадрами игры. Базовый FPS — кадры самой игры; выходной FPS с генерацией — "
         "с вставленными кадрами, это не замер производительности. При базовых 20–30 FPS множители 4× и 6× "
         "умножают артефакты и задержку управления.",
         "frames", env="COGNAC_FRAME_GENERATION", emit="always", required=True,
         value_needs={"3x": "fg-3x", "4x": "fg-4x", "5x": "fg-5x", "6x": "fg-6x"}),
    _row("fg_gen", "choice", ("auto", "fsr", "dlss", "mvfg"), "auto", "Генератор кадров",
         "Авто: FSR для 2×, MVFG для 3×–6×. FSR создаёт только один кадр (2×). MVFG — генератор самого "
         "рантайма, работает на любой карте, до 6×. DLSS Frame Generation — на RTX 40/50; на RTX 20/30 только "
         "через MFG-Unlocker (отдельный переключатель).",
         "frames", env="COGNAC_FRAME_GENERATOR", emit="always", with_key="fg",
         value_needs={"dlss": "fg-dlss", "mvfg": "fg-mvfg"}),
    _row("mfg_unlocker", "flag", ("0", "1"), "0", "MFG-Unlocker для DLSS Frame Generation на RTX 20/30",
         "Сторонний компонент (bin\\mfg). Он представляет видеокарту как RTX 4090, поэтому появляется вторая "
         "папка кэша пайплайнов и шейдеры собираются заново. Включайте только осознанно.",
         "frames", env="COGNAC_MFG_UNLOCKER", needs=("mfg-unlocker",), files=("mfg\\MFGUnlocker.dll",),
         experimental=True),
    _row("pipeline_prewarm", "line", ("off", "512", "1024", "2048"), "off", "Прогрев пайплайнов в простое",
         "Пока игра не ждёт пайплайнов, рантайм заранее собирает те, что ещё не рисовались (число — сколько "
         "держать готовыми): меньше пауз при первом появлении объектов. Переключается в F10.",
         "frames", option="pipeline_prewarm", needs=("pipeline-prewarm",), experimental=True),
    # ---------------------------------------------------------------- experimental
    _row("frame_warp", "flag", ("0", "1"), "0", "Reflex 2 Frame Warp",
         "Экспериментально: готовый кадр сдвигается по последнему положению камеры. Рантайму для этого нужна "
         "библиотека NVIDIA nvngx_latewarp.dll (он ищет её в bin\\dlss, bin\\streamline и в папке моделей NGX "
         "драйвера; импорт — на странице «Компоненты»). NVIDIA рекомендует больше 70 FPS; при 20–30 FPS возможны "
         "артефакты по краям.",
         "experimental", env="COGNAC_FRAME_WARP", needs=("frame-warp",), experimental=True,
         wants=("dlss\\nvngx_latewarp.dll", "streamline\\nvngx_latewarp.dll")),
    _row("frame_warp_deg", "choice", WARP_DEGREES, "1.9", "Frame Warp: предел сдвига, градусы",
         "Наибольший угол, на который сдвигается кадр: от 1,0 до 4,0°, по умолчанию 1,9°.",
         "experimental", env="COGNAC_FRAME_WARP_MAX_DEG", emit="always", needs=("frame-warp",),
         with_key="frame_warp", experimental=True, number=(1.0, 4.0)),
    _row("neural", "flag", ("0", "1"), "0", "DLSS 5 Neural Rendering",
         "Экспериментально: нейросеть меняет свет и материалы готового кадра и снижает FPS. Нужны DLSS и библиотека "
         "nvngx_dlssnr.dll (страница «Компоненты»). С генерацией кадров не работает.",
         "experimental", env="COGNAC_NEURAL_RENDERING", needs=("neural-rendering",), experimental=True,
         files=("dlss\\nvngx_dlssnr.dll", "dlss-nr-compat\\nvngx_dlssnr.dll")),
    _row("neural_scale", "choice", ("25", "50", "75", "100"), "25", "DLSS 5: разрешение модели",
         "Доля каждой стороны кадра, с которой работает нейросеть. Каждый шаг вверх заметно снижает FPS: начните "
         "с 25%. Замеры времени и видеопамяти — на странице «Компоненты».",
         "experimental", env="COGNAC_NEURAL_SCALE", emit="always", needs=("neural-scale",), with_key="neural",
         experimental=True),
    _row("async_compute", "flag", ("0", "1"), "0", "Асинхронный compute (опыт)",
         "Видеокарта выполняет часть вычислений игры одновременно с графикой. Может поднять FPS, когда упор в "
         "видеокарту; на процессоре становится 5 потоков записи вместо 8. Не проверено в игре, по умолчанию "
         "выключено.",
         "experimental", env="COGNAC_ASYNC_COMPUTE", needs=("async-compute",), experimental=True,
         section="untested", lines=("async_compute_enabled = on",), soft=(("COGNAC_SUBRENDER_WORKERS", "5"),)),
    _row("layer_mips_off_thread", "line", ("off", "on"), "off", "Раннее создание текстур",
         "Подгружаемая текстура создаётся в видеопамяти сразу после чтения её данных, в потоке, который их "
         "прочитал, а не в потоке, который отправляет кадр: тому остаётся меньше работы, пока подгружается мир. "
         "Текстуры и их данные те же: изображение не меняется. В игре пока не проверено, по умолчанию выключено. "
         "Переключается в F10.",
         "experimental", option="layer_mips_off_thread", needs=("mips-off-thread",), experimental=True),
    # ---------------------------------------------------------------- the game's world
    _row("weather_fix", "flag", ("0", "1"), "0", "Исправление застрявшей погоды",
         "Правка рантайма: снимает истёкшие удержания погоды и ставит сезон пройденной "
         "главы. Погода меняется по расписанию игры. Только для сборки игры 1.0.2.1.",
         "world", env="COGNAC_WEATHER_FIX", needs=("weather-fix", "rain-fix")),
    _row("game_clock", "line", ("off", "on"), "off", "Часы игрового времени",
         "Показывает игровое время в панели F9. Только для сборки игры 1.0.2.1; на другой сборке — «нет данных».",
         "world", option="game_clock", needs=("game-clock",)),
    _row("weather", "line", ("default", "clear", "rain", "thunder", "fog", "overcast"), "default", "Погода",
         "По умолчанию погоду выбирает игра. Выбранная наступает плавно, за 15 секунд, и держится, пока вы не в "
         "миссии. Только для сборки игры 1.0.2.1; в игре пока не проверено. Переключается в F10.",
         "world", option="weather", needs=("weather",), experimental=True),
    _row("time", "line", ("default", "morning", "day", "evening", "night", "cycle"), "default", "Время суток",
         "По умолчанию время идёт, как в игре. Иначе часы быстро и без скачков доходят до нужного часа и дальше "
         "почти стоят; «Плавная смена» — сутки за 24 минуты. На время миссии игра получает своё время обратно. "
         "Только для сборки игры 1.0.2.1; в игре пока не проверено. Переключается в F10.",
         "world", option="time_of_day", needs=("time-of-day",), experimental=True),
)
ROWS = {row["key"]: row for row in OPTIONAL}
KEYS = tuple(ROWS)
# The keys a settings file of before this table always has (bin\launch.ps1 refused a file without them).
REQUIRED = tuple(row["key"] for row in OPTIONAL if row["required"])
NEW_KEYS = tuple(key for key in KEYS if key not in REQUIRED)
EXPERIMENTAL = tuple(row["key"] for row in OPTIONAL if row["experimental"])
EXPERIMENTAL_ENV = tuple(ROWS[key]["env"] for key in EXPERIMENTAL if ROWS[key]["env"])
# What a safe start leaves of each of those variables: nothing (""), but for the unlocker the word 0. Without the
# variable the runtime takes an unlocker it finds under bin\mfg by itself, or the one its F10 menu's file names.
SAFE_VALUES = {name: {"COGNAC_MFG_UNLOCKER": "0"}.get(name, "") for name in EXPERIMENTAL_ENV}
# The experimental features themselves (not their own settings, as Frame Warp's reach): what a safe start turns off
# and what a failed start is asked about.
EXPERIMENTAL_MAIN = tuple(row["key"] for row in OPTIONAL if row["experimental"] and not row["with_key"])
LINE_KEYS = tuple(row["key"] for row in OPTIONAL if row["kind"] == "line")
# Features a runtime may declare, with what each is in words (the reason shown beside a switch that is off).
FEATURES = {
    "fg-2x": "генерация кадров 2×", "fg-3x": "генерация кадров 3×", "fg-4x": "генерация кадров 4×",
    "fg-5x": "генерация кадров 5×", "fg-6x": "генерация кадров 6×", "fg-dlss": "генератор DLSS Frame Generation",
    "fg-mvfg": "генератор MVFG", "mfg-unlocker": "поддержка MFG-Unlocker", "reflex": "NVIDIA Reflex",
    "frame-warp": "Reflex 2 Frame Warp", "frame-warp-with-dlss-fg": "Frame Warp вместе с DLSS Frame Generation",
    "frame-warp-with-mvfg-fg": "Frame Warp вместе с MVFG", "neural-rendering": "DLSS 5 Neural Rendering",
    "neural-scale": "выбор разрешения модели DLSS 5",
    "weather-fix": "исправление застрявшей погоды", "rain-fix": "исправление застрявшей погоды",
    "weather": "выбор погоды", "time-of-day": "выбор времени суток", "game-clock": "часы игрового времени",
    "sharpener-rcas": "фильтр резкости RCAS", "dlss-reactive-mask": "маска реактивности для DLSS",
    "anisotropy-all": "анизотропная фильтрация для всех поверхностей", "texture-pace": "консольный темп текстур",
    "pipeline-prewarm": "прогрев пайплайнов в простое", "fast-shaders": "быстрые шейдеры",
    "async-compute": "асинхронный compute", "mips-off-thread": "раннее создание подгружаемых текстур",
}
# A switch the runtime lacks is said in these words where the general ones would mislead.
NO_FEATURE = {"weather": "В этом рантайме нет выбора погоды и времени.",
              "time": "В этом рантайме нет выбора погоды и времени."}
VALUE_NAMES = {
    "fg": {"off": "Выкл", "2x": "2×", "3x": "3×", "4x": "4×", "5x": "5×", "6x": "6×"},
    "fg_gen": {"auto": "Авто", "fsr": "FSR", "dlss": "DLSS Frame Generation", "mvfg": "MVFG"},
    "neural_scale": {"25": "25% · быстрее всего", "50": "50%", "75": "75%", "100": "100% · очень медленно"},
    "reflex": {"preset": "Как в профиле", "off": "Выкл", "on": "Вкл", "boost": "Вкл + Boost"},
    "texture_detail": {"0": "Полные", "1": "На уровень ниже", "2": "На два уровня ниже"},
    "upscaler_sharpener": {"nis": "NIS", "rcas": "RCAS"},
    "pipeline_prewarm": {"off": "Выкл", "512": "512", "1024": "1024", "2048": "2048"},
    "weather": {"default": "Как в игре", "clear": "Ясно", "rain": "Дождь", "thunder": "Гроза", "fog": "Туман",
                "overcast": "Пасмурно"},
    "time": {"default": "Как в игре", "morning": "Утро", "day": "День", "evening": "Вечер", "night": "Ночь",
             "cycle": "Плавная смена"},
}
ON_OFF = {"off": "Выкл", "on": "Вкл", "0": "Выкл", "1": "Вкл"}
GROUP_NAMES = {"picture": "Картинка", "frames": "Кадры и задержка", "experimental": "Экспериментальные функции",
               "world": "Мир игры"}

# The settings every Cognac package has: (key, variable, what bin\launch.ps1 makes of the value). None: no variable.
BASE = (
    ("output", "COGNAC_RESOLUTION", lambda v, s: v),
    ("upscaler", "COGNAC_UPSCALER", lambda v, s: v),
    ("scale", "COGNAC_UPSCALER_SCALE", lambda v, s: v),
    ("preset", "COGNAC_DLSS_PRESET", lambda v, s: v),
    ("sharp", "COGNAC_SHARPENING", lambda v, s: v),
    ("af", "COGNAC_ANISOTROPY", lambda v, s: v),
    ("mode", "COGNAC_DISPLAY_MODE", lambda v, s: v),
    ("cap", "COGNAC_FRAME_RATE", lambda v, s: v),
    ("mips", "COGNAC_KEPT_MIPS_MB", lambda v, s: v),
    ("warm", "COGNAC_WARM_MANIFEST", lambda v, s: v),
    ("triggers", "COGNAC_DS_TRIGGERS", lambda v, s: v),
    ("prompts", "COGNAC_PROMPTS", lambda v, s: v),
    ("hdr", "COGNAC_HDR", lambda v, s: "1" if v == "1" else None),
    ("controls", "COGNAC_CONTROLS", lambda v, s: v if v != "auto" else None),
    ("mods", "COGNAC_NO_MODS", lambda v, s: "1" if v == "0" else None),
    ("vsync", "COGNAC_VSYNC", lambda v, s: "1" if v == "1" else None),
    ("tearing", "COGNAC_NO_TEARING", lambda v, s: "1" if s.get("vsync") == "1" or v == "0" else None),
    ("pacing", "COGNAC_EVEN_PACING", lambda v, s: "1" if v == "1" else None),
)
BASE_KEYS = tuple(key for key, _env, _fn in BASE)
BASE_ENV = {key: env for key, env, _fn in BASE}
# Runtime 1.4.2.5: made for a drive through the city on an RTX 3060. The runtime holds each to its frame time.
CITY = ("city-stable-20", "city-quality", "city-performance", "city-smooth-40", "city-smooth-60", "city-stable-25")
# What a profile picks besides the variables: the title's options file (tools\presets).
PRESET_FILES = {"series-x-performance": "settings-series-x-performance.ini",
                "1440p-balanced": "settings-1440p-balanced.ini", "1440p-quality": "settings-1440p-quality.ini",
                "rtx3060-1440p-rt": "settings-rtx3060-1440p-rt.ini",
                "rtx3060-1440p": "settings-rtx3060-1440p.ini", "rtx3060-1440p-quality": "settings-rtx3060-1440p-quality.ini",
                **{profile: f"settings-{profile}.ini" for profile in CITY},
                "street": "settings-street.ini", "metro": "settings-metro.ini", "metro-plus": "settings-metro-plus.ini",
                "quality": "settings-city-clear.ini", "classic": "settings-city-clear.ini"}
DEFAULT_PRESET = "settings-city-v2.ini"
# What a profile turns on besides its options file, as the launcher sets it when the profile is chosen (only the
# keys the active runtime declares; the options file of metro-plus holds the same lines, so the script agrees).
PROFILE_EXTRAS = {"street": {"texture_detail": "1"},
                  "metro-plus": {"upscaler_sharpener": "rcas", "dlss_reactive_mask": "on", "anisotropy_all": "on",
                                 "texture_pace": "on", "pipeline_prewarm": "1024", "fast_shaders": "1"}}
METRO_PLUS_LINES = ("object_detail_distance = 1",)     # the title's own value (metro lowers it to 0.75)
# The two sharpening filters read the same number differently. Measured by the picture package (how much fine
# contrast rises at brightness 0.02 / 0.1 / 0.5): NIS 0.4 = 1.000 / 1.132 / 1.568, RCAS 1.0 = 1.587 / 1.586 / 1.584.
# So RCAS 1 is about NIS 0.4, and RCAS at 0.4 is softer than NIS at 0.4. Only that pair is measured; the other
# pairs are the same proportion (x 2.5) to the nearest value there is.
SHARP_NOTE = "У двух фильтров резкости разная шкала: одно и то же число даёт разную силу. RCAS 1 примерно равно NIS 0.4."
SHARP_FOR_RCAS = {"0.4": "1", "0.3": "0.8", "0.2": "0.5"}      # the NIS value held -> the RCAS value offered
SHARP_FOR_NIS = {"1": "0.4", "0.8": "0.3"}                     # the RCAS value held -> the NIS value offered
SHARP_MEASURED = {("0.4", "1"), ("1", "0.4")}
# The profiles of 1.4.0.8 and later, each with an options file of its own and, as "street", the title's whole stream pool.
FULL_POOL = ("series-x-performance", "1440p-balanced", "1440p-quality", *CITY, "rtx3060-1440p-rt", "rtx3060-1440p",
             "rtx3060-1440p-quality")
# Runtime 1.4.2.1: ray tracing on at 1536x864 into 2560x1440, aimed at 25 frames a second and 6 GB of the card.
RAY_TRACED = "rtx3060-1440p-rt"
# Runtime 1.4.2.2: the same picture size at the console's own options, aimed at 30, and its mode with better rays.
OPTIMIZED = ("rtx3060-1440p", "rtx3060-1440p-quality")
# The profiles named after a card, and the budget of its memory in MB each starts with.
CARD_BUDGET = {RAY_TRACED: 6144, **dict.fromkeys(OPTIMIZED, 8192)}
CARD_NAMED = (*CARD_BUDGET, *CITY)
# The versions whose bin\launch.ps1 leaves the card's budget to DXGI in Series X Performance.
DXGI_BUDGET = ("1.4.1.7", "1.4.1.8", "1.4.1.9", "1.4.2.0", "1.4.2.1", "1.4.2.2", "1.4.2.3", "1.4.2.4", "1.4.2.5", "1.4.2.6", "1.4.2.7", "1.4.2.8", "1.4.2.9", "1.4.3.0", "1.4.3.1")
# Values of the settings every package has that came later than the 1.4.0.0 package: its bin\launch.ps1 stops the
# start at one of them ("Invalid Cognac setting: sharp"). Offered only where the package's own script lists them.
NEWER_VALUES = {"console": ("ps5-pro",), "cap": ("20", "240"), "scale": ("0.60",), "sharp": ("0.8", "1"), "profile": ("console", "metro-plus", "street", *FULL_POOL), "mips": ("256",)}
METRO_PLUS_NOTE = ("Metro+ ещё не проверен в игре: это Metro с новыми строками картинки и обычной дальностью деталей. "
                   "Строки картинки можно переключать прямо в игре (F10), чтобы сравнить; анизотропия всех поверхностей "
                   "меняется только после перезапуска.")
# What a profile is for a safe start: Metro+'s options file turns its experimental rows on by itself.
SAFE_PROFILE = {"metro-plus": "metro"}


def defaults() -> dict:
    return {row["key"]: row["default"] for row in OPTIONAL}


def allowed() -> dict:
    """Every value a key may hold in the file (what the active runtime takes of them: choices())."""
    return {row["key"]: list(row["values"]) for row in OPTIONAL}


# ---------------------------------------------------------------- cognac-features.json

def read_features(root: str | None) -> dict:
    """What a runtime package says it can do: <root>\\cognac-features.json = {"format": 1, "features": [names],
    "label": "...", "experimental": true}. {features, label, experimental, state ("ok" | "missing" | "broken")}:
    a missing or broken file declares nothing (the package then has what every Cognac runtime has had). A byte
    order mark is read over; the file is never written or renamed."""
    out = {"features": [], "label": None, "experimental": False, "state": "missing", "path": None}
    if not root:
        return out
    path = os.path.join(root, FEATURES_FILE)
    out["path"] = path
    try:
        with open(path, encoding="utf-8-sig") as f:
            data = json.load(f)
    except FileNotFoundError:
        return out
    except (OSError, ValueError):
        out["state"] = "broken"
        return out
    if not isinstance(data, dict) or data.get("format") != 1 or not isinstance(data.get("features", []), list):
        out["state"] = "broken"
        return out
    out["state"] = "ok"
    out["features"] = declared_of(data)
    label = data.get("label")
    out["label"] = label.strip()[:60] if isinstance(label, str) and label.strip() else None
    out["experimental"] = data.get("experimental") is True
    return out


def declared_of(data: object) -> list[str]:
    """The feature names of a features file's content (its "features" list); none without it."""
    listed = data.get("features") if isinstance(data, dict) else None
    if not isinstance(listed, list):
        return []
    return [name for name in listed if isinstance(name, str) and re.fullmatch(r"[a-z0-9][a-z0-9-]{0,47}", name)]


def _feature_text(names) -> str:
    return " или ".join(f"«{name}»" for name in names)


def generator(settings: dict) -> str:
    """The frame generator a start uses: the chosen one; "auto" is FSR for 2x and MVFG above (FSR makes one
    picture between two frames)."""
    chosen = settings.get("fg_gen", ROWS["fg_gen"]["default"])
    if chosen != "auto":
        return chosen
    return "mvfg" if settings.get("fg", "off") in HIGH_MULTIPLIERS else "fsr"


def has_file(root: str | None, row: dict) -> bool:
    """Whether one of the row's files is under <root>\\bin (True for a row without files, or without a root)."""
    if not row["files"] or not root:
        return True
    return any(os.path.isfile(os.path.join(root, "bin", rel)) for rel in row["files"])


def value_of(settings: dict, key: str) -> str:
    """The value a key has for a start: the file's; without the key the profile's own (`profiles`), else the
    default."""
    row = ROWS[key]
    if key in settings:
        return settings[key]
    return row["profiles"].get(settings.get("profile"), row["default"])


def on(settings: dict, key: str) -> bool:
    return value_of(settings, key) != ROWS[key]["default"]


def availability(declared, settings: dict | None = None, context: dict | None = None) -> dict:
    """{key: {available, reason, values: {value: reason | None}}} for the active runtime: a switch the runtime does
    not declare is unavailable with the reason; so is a value that needs a feature of its own, a component whose
    file is not there, and a combination the rules forbid (with what the settings hold now). `context`: {root (the
    package: its files), class, vendor (the selected adapter, backend/machine.py; None = not known, nothing is
    refused for the card then)}."""
    declared = set(declared or ())
    settings = settings or {}
    context = context or {}
    cls, vendor, root = context.get("class"), context.get("vendor"), context.get("root")
    script = context.get("script_keys")       # the keys the package's own script handles; None: not looked at
    rtx = cls in ("rtx20", "rtx30", "rtx40", "rtx50", "rtx") if cls else None
    out = {}
    for row in OPTIONAL:
        reason = None
        if script is not None and row["key"] not in script and (row["kind"] in ("line", "lines") or row["lines"]):
            # A line of the title's options file is written by the package's script: a variable can be handed to an
            # older script for one start, a line cannot.
            reason = ("Скрипт запуска этой сборки рантайма (bin\\launch.ps1) не дописывает строки в файл настроек "
                      "игры: переключатель появится с обновлением рантайма.")
        elif row["needs"] and not declared.intersection(row["needs"]):
            reason = NO_FEATURE.get(row["key"]) or (
                f"Активный рантайм не объявляет {_feature_text(row['needs'])} в {FEATURES_FILE}: "
                f"функции «{FEATURES.get(row['needs'][0], row['needs'][0])}» в нём нет.")
        elif not has_file(root, row):
            reason = ("Нет файла " + " или ".join("bin\\" + rel for rel in row["files"])
                      + ": установите или импортируйте компонент на странице «Компоненты».")
        values = {}
        for value in row["values"]:
            need = row["value_needs"].get(value)
            values[value] = (f"Рантайм не объявляет «{need}» ({FEATURES.get(need, need)})."
                             if need and need not in declared else None)
        out[row["key"]] = {"available": reason is None, "reason": reason, "values": values}
        if reason is None and row["wants"] and root and not any(
                os.path.isfile(os.path.join(root, "bin", rel)) for rel in row["wants"]):
            out[row["key"]]["note"] = (
                "В папке рантайма нет " + " и ".join("bin\\" + rel for rel in row["wants"]) + ": рантайм ещё поищет "
                "библиотеку в папке моделей NGX драйвера. Если не найдёт — функция не включится, а игра запустится "
                "без неё. Импорт библиотеки — на странице «Компоненты».")

    def refuse(key: str, value: str, text: str) -> None:
        if out[key]["values"].get(value) is None:
            out[key]["values"][value] = text

    def refuse_row(key: str, text: str) -> None:
        if out[key]["available"]:
            out[key].update(available=False, reason=text)

    # City chooses a single model for the selected architecture. Keep older signed-only builds strict.
    if "city-nr-ngx" in declared:
        compat = "city-nr-compat" in declared and cls in ("rtx30", "rtx40")
        folder = "dlss-nr-compat" if compat else "dlss"
        reason = None
        if not compat and cls != "rtx50":
            reason = ("Для City нужна GeForce RTX 30, 40 или 50 с определённой архитектурой."
                      if "city-nr-compat" in declared else "Для DLSS 5 в этой версии City нужна GeForce RTX 50.")
        elif context.get("city_nr_problem"):
            reason = context["city_nr_problem"]
        elif settings.get("upscaler", "dlss") != "dlss":
            reason = "Сначала выберите DLSS в разделе «Апскейлинг и кадры»."
        elif root and not os.path.isfile(os.path.join(root, "bin", folder, "nvngx_dlssnr.dll")):
            reason = ("Для RTX 30/40 нужна сборка openNR. В «Компонентах» нажмите «Установить и включить»."
                      if compat else "Нет подписанной модели NVIDIA для RTX 50. Нажмите «Установить и включить» в «Компонентах».")
        if reason:
            out["neural"].update(available=False, reason=reason)

    if "city-warp-direct" in declared:
        if context.get("city_warp_ready") is False:
            refuse_row("frame_warp", "Установите проверенную библиотеку Frame Warp в компонентах.")
        elif settings.get("upscaler", "dlss") != "dlss":
            refuse_row("frame_warp", "Для Frame Warp в City выберите масштабирование DLSS.")
    if "city-streamline" in declared and root:
        ampere = cls == "rtx30" and "city-ampere-fg" in declared and "mfg-unlocker" in declared
        if not ampere and cls not in ("rtx40", "rtx50"):
            refuse("fg_gen", "dlss", "Для генерации DLSS выберите совместимую GeForce RTX 30, 40 или 50.")
        elif context.get("city_sl_ready") is False:
            refuse("fg_gen", "dlss", "Установите Streamline на странице «Компоненты».")
        if not ampere:
            refuse_row("mfg_unlocker", "В City этот режим совместимости предназначен для RTX 30.")
        elif context.get("city_mfg_ready") is False:
            refuse_row("mfg_unlocker", "Установите проверенный комплект для RTX 30 в компонентах.")

    # The card (when it is known): Reflex is NVIDIA's, Frame Warp and DLSS frame generation need an RTX card.
    if vendor and vendor != "nvidia":
        for value in ("on", "boost"):
            refuse("reflex", value, "NVIDIA Reflex работает только на видеокартах NVIDIA.")
        refuse_row("shadow_blocks_fix", "Обход нужен только видеокартам NVIDIA.")
    if rtx is False:
        refuse("fg_gen", "dlss", "DLSS Frame Generation работает только на GeForce RTX.")
        refuse_row("mfg_unlocker", "MFG-Unlocker нужен только картам GeForce RTX 20/30.")
        refuse_row("frame_warp", "Reflex 2 Frame Warp работает только на GeForce RTX.")
        refuse_row("neural", "DLSS 5 Neural Rendering работает только на GeForce RTX.")
    if cls in ("rtx20", "rtx30") and value_of(settings, "mfg_unlocker") != "1":
        refuse("fg_gen", "dlss", "На RTX 20/30 DLSS Frame Generation работает только через MFG-Unlocker: "
                                 "сначала включите его отдельным переключателем.")
    if cls in ("rtx40", "rtx50"):
        refuse_row("mfg_unlocker", "На RTX 40/50 DLSS Frame Generation работает без MFG-Unlocker.")
    if cls == "rtx40":
        # Without an MFG-Unlocker, which the line above refuses here, the runtime takes no more than NGX reports for
        # these cards, one generated frame (larp-gpu mfg.rs, effective_max_generated): more would silently be 2x.
        # With one (COGNAC_MFG_UNLOCKER=1 or the external library) that file allows up to 6x on RTX 40 as well.
        if settings.get("fg_gen", "auto") == "dlss":
            for value in HIGH_MULTIPLIERS:
                refuse("fg", value, "DLSS Frame Generation на RTX 40 создаёт один кадр (2×): для большего множителя "
                                    "выберите генератор MVFG.")
        if settings.get("fg", "off") in HIGH_MULTIPLIERS:
            refuse("fg_gen", "dlss", "DLSS Frame Generation на RTX 40 создаёт один кадр (2×): сначала выберите "
                                     "множитель 2×, а для большего подходит MVFG.")
    # FSR makes one picture between two frames.
    chosen = settings.get("fg_gen", "auto")
    if chosen == "fsr":
        for value in HIGH_MULTIPLIERS:
            refuse("fg", value, "FSR создаёт один кадр (2×): для большего множителя выберите MVFG или DLSS.")
    elif chosen == "auto" and "fg-mvfg" not in declared:
        for value in HIGH_MULTIPLIERS:
            refuse("fg", value, "Множители выше 2× делает MVFG или DLSS, а рантайм не объявляет «fg-mvfg».")
    if settings.get("fg", "off") in HIGH_MULTIPLIERS:
        refuse("fg_gen", "fsr", "FSR создаёт один кадр (2×): сначала выберите множитель 2×.")
    # Frame Warp against the frame generation chosen now, and the other way round.
    if value_of(settings, "frame_warp") != "1":
        blocked = warp_conflict(dict(settings, frame_warp="1"), declared)
        if blocked and out["frame_warp"]["available"]:
            out["frame_warp"]["blocked"] = blocked
    else:
        for value in ROWS["fg"]["values"]:
            if value != "off":
                blocked = warp_conflict(dict(settings, fg=value), declared)
                if blocked:
                    refuse("fg", value, blocked)
    return out


def choices(declared) -> dict:
    """{key: [values]} the active runtime takes (a key it does not have keeps only its default)."""
    found = availability(declared, {"fg_gen": "mvfg"})
    return {row["key"]: [v for v in row["values"] if found[row["key"]]["available"]
                         and (found[row["key"]]["values"][v] is None or v == row["default"])] or [row["default"]]
            for row in OPTIONAL}


def warp_conflict(settings: dict, declared) -> str | None:
    """Why Frame Warp cannot go with the frame generation the settings hold; None when it can (or is off). With
    DLSS Super Resolution alone it always can."""
    declared = set(declared or ())
    if settings.get("frame_warp", "0") != "1" or settings.get("fg", "off") == "off":
        return None
    used = generator(settings)
    if used == "dlss":
        if "frame-warp-with-dlss-fg" in declared:
            return None
        return ("Frame Warp вместе с DLSS Frame Generation работает только в рантайме, который объявляет "
                "«frame-warp-with-dlss-fg». Выключите генерацию кадров или Frame Warp.")
    if used in ("fsr", "xess"):
        return (f"Frame Warp нельзя совмещать с генерацией кадров {'FSR' if used == 'fsr' else 'XeSS'}: "
                "вставленные ею кадры не проходят через сдвиг, картинка будет дёргаться. Выключите генерацию кадров "
                "или Frame Warp.")
    if f"frame-warp-with-{used}-fg" in declared:
        return None
    return (f"Frame Warp вместе с генератором {used.upper()} рантайм не объявляет: выключите генерацию кадров "
            "или Frame Warp.")


def problems(settings: dict, declared, context: dict | None = None) -> list[str]:
    """Why these settings cannot be kept for the active runtime: [] when they can. A value the runtime does not
    declare, a component that is not installed, an FSR multiplier above 2x, a forbidden Frame Warp pairing."""
    found = availability(declared, settings, context)
    out = []
    for row in OPTIONAL:
        value = settings.get(row["key"], row["default"])
        if value == row["default"]:
            continue
        if row["with_key"] and not on(settings, row["with_key"]):
            continue        # kept in the file, not used while its parent is off
        info = found[row["key"]]
        name = VALUE_NAMES.get(row["key"], ON_OFF).get(value, value)
        if not info["available"]:
            out.append(f"{row['label']}: {info['reason']}")
        elif info["values"].get(value):
            out.append(f"{row['label']} «{name}»: {info['values'][value]}")
    conflict = warp_conflict(settings, declared)
    if conflict and conflict not in " ".join(out):
        out.append(conflict)
    return out


def profile_extras(profile: str, declared, previous: str | None = None) -> dict:
    """The optional keys choosing `profile` sets: its extras (PROFILE_EXTRAS) that the active runtime declares; and,
    when the profile left was one with extras, those keys back at their defaults."""
    found = availability(declared, {"fg_gen": "mvfg"})
    out = {}
    if previous in PROFILE_EXTRAS and previous != profile:
        out.update({key: ROWS[key]["default"] for key in PROFILE_EXTRAS[previous]})
    for key, value in PROFILE_EXTRAS.get(profile, {}).items():
        if found[key]["available"] and found[key]["values"].get(value) is None:
            out[key] = value
        else:
            out.pop(key, None)
    return out


def profile_missing(profile: str, declared) -> list[str]:
    """The extras of a profile the active runtime does not declare (it skips those lines), by their labels."""
    found = availability(declared, {"fg_gen": "mvfg"})
    return [ROWS[key]["label"] for key in PROFILE_EXTRAS.get(profile, {}) if not found[key]["available"]]


# ---------------------------------------------------------------- what a start sets

def safe_settings(settings: dict) -> dict:
    """The settings a safe start takes (bin\\launch.ps1 -SafeMode does the same): another profile for one whose options
    file turns experimental rows on (SAFE_PROFILE), with a sharpness made for RCAS put back to NIS's where NIS is
    the filter then. The experimental rows themselves are left out by emitted(). The same dict where nothing is to
    be changed; the one given is never written to."""
    profile = SAFE_PROFILE.get(settings.get("profile"))
    if profile is None:
        return settings
    out = dict(settings, profile=profile)
    if out.get("sharp") in SHARP_FOR_NIS and value_of(out, "upscaler_sharpener") != "rcas":
        out["sharp"] = SHARP_FOR_NIS[out["sharp"]]
    return out


def emitted(settings: dict, declared, safe: bool = False, root: str | None = None) -> tuple[list, list, list]:
    """([(variable, value)], [(section, "option = value")], notes): the OPTIONAL variables a start sets and the
    lines it appends to the copied options file for these settings, exactly as bin\\launch.ps1's table code does.
    `settings` is the settings FILE's content (a key it does not hold has its default, a line row is then not
    appended at all). What the runtime does not declare is left out (with a note), so is a component whose file is
    not under `root`\\bin; a forbidden Frame Warp pairing leaves Frame Warp out; safe=True leaves every
    experimental row out and adds COGNAC_SAFE_MODE=1."""
    declared = set(declared or ())
    settings = settings or {}
    notes, values = [], {}
    own = user_env(root)
    for row in OPTIONAL:
        key = row["key"]
        value = value_of(settings, key)
        if value not in row["values"]:
            value = row["default"]
        if value != row["default"]:
            need = row["value_needs"].get(value)
            if row["needs"] and not declared.intersection(row["needs"]):
                notes.append(f"{key}={value} не передан: рантайм не объявляет {_feature_text(row['needs'])}.")
                value = row["default"]
            elif need and need not in declared:
                notes.append(f"{key}={value} не передан: рантайм не объявляет «{need}».")
                value = row["default"]
            elif key == "neural" and "city-nr-ngx" in declared and (
                    settings.get("upscaler", "dlss") != "dlss" or (root and "city-nr-compat" not in declared
                    and not os.path.isfile(os.path.join(root, "bin", "dlss", "nvngx_dlssnr.dll")))):
                notes.append("DLSS 5 в City требует DLSS Super Resolution и подходящую модель.")
                value = row["default"]
            elif not has_file(root, row):
                notes.append(f"{key}={value} не передан: нет файла "
                             + " или ".join("bin\\" + rel for rel in row["files"]) + ".")
                value = row["default"]
        values[key] = value
    # The generator of this start; FSR makes 2x only; MVFG and DLSS must be declared.
    used = values["fg_gen"]
    if used == "auto":
        used = "mvfg" if values["fg"] in HIGH_MULTIPLIERS else "fsr"
        if used == "mvfg" and "fg-mvfg" not in declared:
            notes.append(f"fg={values['fg']} не передан: множители выше 2× делает MVFG, а рантайм не объявляет «fg-mvfg».")
            values["fg"] = "off"
    values["fg_gen"] = used
    if values["fg"] in HIGH_MULTIPLIERS and used == "fsr":
        notes.append(f"fg={values['fg']} не передан: FSR создаёт один кадр (2×).")
        values["fg"] = "off"
    if values["frame_warp"] == "1" and values["fg"] != "off":
        if used in ("fsr", "xess") or f"frame-warp-with-{used}-fg" not in declared:
            notes.append("Frame Warp не передан: " + (warp_conflict(dict(values, fg_gen=used), declared) or ""))
            values["frame_warp"] = "0"
    skip = set(EXPERIMENTAL) if safe else set()
    env, lines = [], []
    for row in OPTIONAL:
        key, value = row["key"], values[row["key"]]
        if key in skip:
            continue
        if row["kind"] == "line":
            # Only a key the file holds, and only for a runtime that declares the row: then even its default is
            # written, so that it wins over the profile's own line.
            if key in settings and settings[key] in row["values"] and (
                    not row["needs"] or declared.intersection(row["needs"])):
                lines.append((row["section"], f"{row['option']} = {settings[key]}"))
            continue
        if row["kind"] == "lines":
            if value == "1":
                lines.extend((row["section"], text) for text in row["lines"])
            continue
        parent = row["with_key"]
        if parent and (parent in skip or values[parent] == ROWS[parent]["default"]):
            continue
        if row["emit"] == "on" and value == row["default"]:
            continue
        env.append((row["env"], "1" if row["kind"] == "flag" else value))
        if row["kind"] == "flag":
            lines.extend((row["section"], text) for text in row["lines"])
            for name, soft_value in row["soft"]:
                if name in own:
                    notes.append(f"{name}={own[name]} задан вами (user.env) и оставлен как есть"
                                 + (": асинхронный compute игры не включается при 6 и более потоках."
                                    if name == "COGNAC_SUBRENDER_WORKERS" else "."))
                else:
                    env.append((name, soft_value))
    if safe:
        env.append((SAFE_ENV, "1"))
    # As the script writes them: the [picture] rows first, then the title's untested ones.
    lines = [line for line in lines if line[0] == "picture"] + [line for line in lines if line[0] != "picture"]
    return env, lines, notes


def user_env(root: str | None) -> dict:
    """{NAME: value} of the package's user.env as bin\\launch.ps1 reads it (NAME=value lines, `#` or `;` comments, a
    former LARP_/VICTORIA_ name read as COGNAC_, an empty value takes the variable away). Read, never written;
    user.ps1 cannot be read this way (it is a script) and is only named by the launch check."""
    out: dict = {}
    if not root:
        return out
    try:
        with open(os.path.join(root, "user.env"), encoding="utf-8-sig", errors="replace") as f:
            rows = f.read().splitlines()
    except OSError:
        return out
    for row in rows:
        text = row.strip()
        found = re.fullmatch(r"([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)", text) if text and text[0] not in "#;" else None
        if not found:
            continue
        name = re.sub(r"^(LARP|VICTORIA)_", "COGNAC_", found.group(1))
        value = found.group(2)
        if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
            value = value[1:-1]
        if value:
            out[name] = value
        else:
            out.pop(name, None)
    return out


def preset_file(settings: dict) -> str:
    console = settings.get("console")
    if console == "ps5-pro":
        return "settings-ps5-pro.ini"
    if settings.get("profile") == "console":
        return PRESET_FILES["quality" if console == "series-s" else "series-x-performance"]
    if console == "series-s" and settings.get("profile") in FULL_POOL:
        return PRESET_FILES["quality"]
    return PRESET_FILES.get(settings.get("profile"), DEFAULT_PRESET)


def preset_rays(settings: dict, root: str) -> bool | None:
    """Whether the options file of these settings leaves the sun's shadows and the reflections to rays: False with
    `ray_tracing = off` in it, True otherwise (the runtime's own value); None for a file that cannot be read."""
    try:
        with open(os.path.join(root, "tools", "presets", preset_file(settings)), encoding="utf-8-sig") as f:
            found = re.findall(r"^\s*ray_tracing\s*=\s*(\S+)", f.read(), re.M)
    except (OSError, UnicodeDecodeError):
        return None
    return not found or found[-1].lower() not in ("off", "0", "false", "no")


def _options(root: str | None) -> dict:
    """{key: number} of the package's options.ini: 0 for a value that is no number (`default`), {} without the file."""
    out = {}
    try:
        with open(os.path.join(root or "", "options.ini"), encoding="utf-8-sig") as f:
            for line in f:
                key, _, value = re.split(r"[;#]", line, maxsplit=1)[0].partition("=")
                value = value.strip()
                out[key.strip().lower()] = int(value) if re.fullmatch(r"[1-9][0-9]{0,6}", value) else 0
    except (OSError, ValueError):
        pass
    return out


def arguments(settings: dict, root: str | None = None) -> list[str]:
    """What the settings put on Cognac.exe's command line (bin\\launch.ps1): the console and the intro."""
    out = ["--console", "series-s"] if settings.get("console", "series-s") == "series-s" else []
    if settings.get("console") == "ps5-pro" or settings.get("profile") == "console" or (
            root and settings.get("profile") == "series-x-performance"):
        try:
            with open(os.path.join(root or "", "cognac-runtime.json"), encoding="utf-8-sig") as f:
                manifest = json.load(f)
        except (OSError, ValueError):
            manifest = {}
        if settings.get("console") == "ps5-pro" or settings.get("profile") == "console" or (
                isinstance(manifest, dict) and manifest.get("version") in DXGI_BUDGET):
            # Mirror launch.ps1. The default uses the live DXGI grant.
            series_s = settings.get("console") == "series-s"
            out = ["--console", "series-s" if series_s else "series-x"]
            opt = _options(root)
            if opt.get("stream_budget", 0) >= 3977:
                out += ["--stream-budget", str(opt["stream_budget"])]
            if opt.get("card_budget") and isinstance(manifest, dict) and manifest.get("version") in DXGI_BUDGET:
                out += ["--card-budget", str(max(6144, min(8192, opt["card_budget"])))]
        else:
            out += ["--card-budget", "9216"]
    elif settings.get("profile") in CITY and settings.get("console") != "series-s":
        # No budget of the script's: the runtime follows the live DXGI grant. The player's own ceiling stands.
        opt = _options(root)
        out = ["--console", "series-x"]
        if opt.get("stream_budget", 0) >= 3977:
            out += ["--stream-budget", str(opt["stream_budget"])]
        if opt.get("card_budget"):
            out += ["--card-budget", str(max(6144, min(8192, opt["card_budget"])))]
    elif settings.get("profile") in CARD_BUDGET and settings.get("console") != "series-s":
        opt = _options(root)
        out = ["--console", "series-x"]
        if opt.get("stream_budget", 0) >= 3977:
            out += ["--stream-budget", str(opt["stream_budget"])]
        out += ["--card-budget", str(max(6144, min(8192, opt.get("card_budget") or CARD_BUDGET[settings["profile"]])))]
    elif settings.get("profile") in ("street", *FULL_POOL):
        out += ["--card-budget", "9216"]
    return out + ["--"] + ([] if settings.get("intro") == "1" else ["-skipToIIS"])


def render_size(output: str, scale: str) -> str | None:
    """The size the title renders at before the upscaler: each side of the output times the scale, to the nearest
    multiple of 16 (as the runtime rounds it)."""
    try:
        width, height = (int(part) for part in str(output).split("x"))
        factor = float(scale)
    except ValueError:
        return None
    return "x".join(str(max(1, min(side // 16, int(side * factor / 16 + 0.5))) * 16) for side in (width, height))


def predict(settings: dict, declared, safe: bool = False, root: str | None = None) -> dict:
    """What a start through bin\\launch.ps1 in its profile mode gives Cognac.exe for these settings (the file's
    content): {env {variable: value} (the variables a setting decides, BASE and OPTIONAL, and what the package's
    user.env leaves standing; the folders and the script's other fixed switches are not listed), options [(section,
    line)] appended to the copied options file, preset (the profile's options file), profile (the one of this start:
    a safe one takes another for Metro+), arguments, output, render (the
    size the title renders at), own {variable: value} (user.env lines that stay in effect), overridden {variable:
    [user.env's value, the start's]} (user.env lines the settings win over), user_ps1 (the package has a user.ps1:
    a script, which cannot be read ahead), notes}. The order is the script's: its own lines, then user.env, then
    the settings file's switches."""
    if safe:
        settings = safe_settings(settings)
    own = {name: value for name, value in user_env(root).items() if name.startswith("COGNAC_")}
    env = {"COGNAC_CITY_NATIVE_MATH": "1"}              # the script's own line, before user.env
    env.update(own)
    env["COGNAC_MFG_UNLOCKER"] = "0"                    # set in the profile path, after user.env
    decided = {}
    for key, name, make in BASE:
        if key in settings:
            value = make(settings[key], settings)
            if value is not None:
                decided[name] = value
    if settings.get("console") == "ps5-pro":
        decided["COGNAC_PROFILE_NAME"] = "PS5-Pro"
    elif settings.get("profile") == "console":
        decided["COGNAC_PROFILE_NAME"] = settings.get("console", "series-x")
    pairs, lines, notes = emitted(settings, declared, safe, root)
    decided.update(pairs)
    env.update(decided)
    if safe:
        for name, value in SAFE_VALUES.items():         # after everything else
            env.pop(name, None)
            if value:
                env[name] = value
    upscaled = settings.get("upscaler", "off") != "off"
    return {"env": env, "options": lines, "preset": preset_file(settings), "profile": settings.get("profile"),
            "arguments": arguments(settings, root),
            "output": settings.get("output"),
            "render": render_size(settings.get("output", ""), settings.get("scale", "1")) if upscaled else None,
            "own": {name: value for name, value in own.items() if env.get(name) == value and name not in decided},
            "overridden": {name: [value, env.get(name)] for name, value in own.items() if env.get(name) != value},
            "user_ps1": bool(root) and os.path.isfile(os.path.join(root, "user.ps1")), "notes": notes}


# ---------------------------------------------------------------- the launcher's own start (-Set)

def script_keys(text: str | None) -> set:
    """The settings keys a package's bin\\launch.ps1 handles itself: those of its table of switches (the rows between
    its `cognac-features` marks, and rows of its own beside them, as Cognac Next's script has); none for a script
    of before the table."""
    if not text or MARK_BEGIN not in text or MARK_END not in text:
        return set()
    return set(re.findall(r"@\{\s*key\s*=\s*'([a-z_]+)'", text))


def script_same(text: str | None) -> bool:
    """Whether a package's bin\\launch.ps1 holds exactly this launcher's table (ps1_block): then what a start gives
    the runtime is known line by line (predict); another table (an older package, Cognac Next's own script) is
    predicted by this launcher's table and may differ in its details."""
    if not text or MARK_BEGIN not in text or MARK_END not in text:
        return False
    block = text[text.index(MARK_BEGIN):text.index(MARK_END) + len(MARK_END)]
    return block.replace("\r\n", "\n") == ps1_block()


def script_safe(text: str | None) -> bool:
    """Whether a package's bin\\launch.ps1 has the -SafeMode switch (a safe start done by the script itself)."""
    return bool(text) and re.search(r"\[switch\]\s*\$SafeMode\b", text) is not None


def script_experimental(text: str | None) -> set:
    """The settings keys a package's bin\\launch.ps1 counts as experimental: what its -SafeMode leaves out."""
    return set(re.findall(r"@\{\s*key\s*=\s*'([a-z_]+)'[^\n]*\bexperimental\s*=\s*'1'", text or ""))


def script_allowed(text: str | None) -> dict:
    """{key: [values]} of the `$allowed` table of a package's bin\\launch.ps1: the values of the settings every
    package has that this script takes (it stops the start at any other: "Invalid Cognac setting: <key>"). {} for a
    script without the table, or one that cannot be read."""
    found = re.search(r"\$allowed\s*=\s*@\{(.*?)\n\s*\}", text or "", re.S)
    if not found:
        return {}
    return {key: values.split("|") for key, values in re.findall(r"\b([a-z_]+)\s*=\s*'([^'\n]*)'", found.group(1))}


def base_choices(allowed: dict, script_text: str | None) -> dict:
    """The launcher's own lists of the settings every package has (`allowed`), cut to what the package's script
    takes: a value the script does not list is never offered, saved or recommended for that package. A script
    whose table cannot be read is taken as one of before the newer values (NEWER_VALUES)."""
    listed = script_allowed(script_text)
    return {key: [value for value in values
                  if (value in listed[key] if key in listed else value not in NEWER_VALUES.get(key, ()))]
            for key, values in allowed.items()}


def sharp_offer(settings: dict, sharp_values) -> dict | None:
    """The sharpness to OFFER (never set by itself) when the number the settings hold was made for the other
    filter: RCAS chosen with a value of NIS's scale (0.4 or lower), or NIS with one of RCAS's (0.8, 1). {value,
    text, measured}; None when there is nothing to offer, or the package does not take the matching value."""
    sharp = settings.get("sharp")
    rcas = settings.get("upscaler_sharpener", ROWS["upscaler_sharpener"]["default"]) == "rcas"
    if settings.get("upscaler") != "dlss":
        return None     # the filter is DLSS's
    value = (SHARP_FOR_RCAS if rcas else SHARP_FOR_NIS).get(sharp)
    if value is None or value not in sharp_values:
        return None
    measured = (sharp, value) in SHARP_MEASURED
    how = "по замеру контраста мелких деталей" if measured else "по той же пропорции, без отдельного замера"
    if rcas:
        text = (f"Выбран фильтр RCAS, а резкость {sharp} подобрана для NIS: с RCAS картинка станет мягче. "
                f"Той же силе у RCAS соответствует примерно {value} ({how}).")
    else:
        text = (f"Выбран фильтр NIS, а резкость {sharp} подобрана для RCAS: с NIS она заметно сильнее. "
                f"Той же силе у NIS соответствует примерно {value} ({how}).")
    return {"value": value, "text": text, "measured": measured, "label": f"Поставить {value}"}


def experimental_on(predicted: dict) -> list[str]:
    """The experimental features a start really passes (predict()'s answer): by the variable, or by the option line
    of a row that has no variable: the appended line, else the one the profile's own options file holds (Metro+)."""
    env = predicted.get("env") or {}
    lines = dict(text.split(" = ", 1) for _section, text in predicted.get("options") or () if " = " in text)
    preset = PROFILE_EXTRAS.get(predicted.get("profile"), {})
    out = []
    for key in EXPERIMENTAL_MAIN:
        row = ROWS[key]
        if row["kind"] == "line":
            passed = lines.get(row["option"], preset.get(key, row["default"])) != row["default"]
        else:
            passed = bool(row["env"]) and env.get(row["env"], "0") != "0"      # (every start says COGNAC_MFG_UNLOCKER)
        if passed:
            out.append(key)
    return out


def forces_city_detail(text: str | None) -> bool:
    """A script of before 2026-12-15 sets COGNAC_CITY_DETAIL=1 whenever the profile is metro."""
    return bool(text) and re.search(r"profile\s+-eq\s+'metro'\)\s*\{\s*\$profileSwitches\s*\+=\s*'COGNAC_CITY_DETAIL=1'",
                                    text) is not None


def set_words(settings: dict, declared, script_text: str | None = None, safe: bool = False,
              root: str | None = None) -> tuple[list[str], list[str]]:
    """(["NAME=VALUE", ...], notes) the launcher hands to bin\\launch.ps1 as -Set for one start (never written
    anywhere; an empty value takes the variable away; -Set is applied after the settings file, user.env and
    user.ps1, so it wins). Normally nothing: the script reads the settings file itself. It carries
    - a safe start: COGNAC_SAFE_MODE=1 and every experimental variable taken away (the unlocker told 0);
    - the OPTIONAL variables a script of before the table does not handle, so that a newer launcher's settings still
      reach an older package's runtime (option lines cannot travel this way: such a script is said not to take them);
    - COGNAC_CITY_DETAIL taken away where an older script forces it for the metro profile while `detail` is off."""
    pairs, lines, notes = emitted(settings, declared, safe, root)
    handled = script_keys(script_text)
    by_env = {row["env"]: row for row in OPTIONAL if row["env"]}
    words = []
    if safe:
        # A script with -SafeMode leaves the experimental rows out itself (their option lines too) and is given
        # that switch (script_safe), and the variable of a row its own table does not count among them (Cognac
        # Next's); an older one is handed them all: it writes no option line anyway.
        itself = script_experimental(script_text) if script_safe(script_text) else set()
        words = [f"{row['env']}={SAFE_VALUES[row['env']]}" for row in OPTIONAL
                 if row["env"] in SAFE_VALUES and row["key"] not in itself]
        if not script_safe(script_text):
            words.insert(0, f"{SAFE_ENV}=1")
        notes = notes + ["Безопасный запуск: экспериментальные функции выключены на этот запуск, настройки не изменены."]
    for env, value in pairs:
        row = by_env.get(env)
        if row is None or row["key"] in handled:
            continue
        if row["key"] == "fg" and value in ("off", "2x"):
            continue        # every script passes off and 2x itself
        if row["key"] == "fg_gen" and value == "fsr":
            continue        # as every script does for 2x
        if row["key"] == "texture_detail" and value == row["default"]:
            continue        # every script sets COGNAC_TEXTURE_DETAIL=0 itself
        words.append(f"{env}={value}")
    if lines and not handled:
        notes = notes + ["Скрипт запуска этой сборки не дописывает строки в файл настроек игры: "
                         + ", ".join(text for _section, text in lines) + " не применены."]
    if (not safe and settings.get("profile") == "metro" and not on(settings, "detail")
            and forces_city_detail(script_text)):
        words.append("COGNAC_CITY_DETAIL=")
        notes = notes + ["Скрипт запуска этой сборки включает фильтр City Detail для профиля Metro: лаунчер "
                         "снимает его на этот запуск, потому что «Фильтр City Detail» выключен."]
    return words, notes


# ---------------------------------------------------------------- bin\launch.ps1's table

def ps1_block() -> str:
    """The OPTIONAL rows as the PowerShell lines between the `cognac-features` marks of bin\\launch.ps1."""
    lines = [MARK_BEGIN + " (generated: python -I launcher\\cognac\\backend\\features.py; do not edit by hand)",
             "$featureRows = @("]
    for row in OPTIONAL:
        fields = [("key", row["key"]), ("kind", row["kind"]), ("env", row["env"]), ("option", row["option"]),
                  ("lines", "|".join(row["lines"])), ("section", row["section"]),
                  ("values", "|".join(row["values"])), ("default", row["default"]), ("emit", row["emit"]),
                  ("needs", "|".join(row["needs"])),
                  ("valueNeeds", "|".join(f"{v}={n}" for v, n in row["value_needs"].items())),
                  ("with", row["with_key"]), ("files", "|".join(row["files"])),
                  ("profiles", "|".join(f"{p}={v}" for p, v in row["profiles"].items())),
                  ("soft", "|".join(f"{n}={v}" for n, v in row["soft"])),
                  ("experimental", "1" if row["experimental"] else "0")]
        lines.append("    @{ " + "; ".join(f"{name} = '{value}'" for name, value in fields) + " }")
    lines += [")", MARK_END]
    return "\n".join(lines)


def table() -> list[dict]:
    """The final table for a report or a page: [{feature, key, kind, to (the variable, or the option line), values,
    default}]."""
    rows = []
    for row in OPTIONAL:
        if row["kind"] == "line":
            to = f"строка {row['option']} = <значение>"
        elif row["kind"] == "lines":
            to = "строки " + "; ".join(row["lines"])
        else:
            to = " + ".join([row["env"]] + [f"{n}={v}" for n, v in row["soft"]]
                            + [f"строка {text}" for text in row["lines"]])
        rows.append({"feature": " | ".join(row["needs"]) or "(есть в каждом рантайме Cognac)", "key": row["key"],
                     "kind": row["kind"], "to": to, "values": list(row["values"]) if not row["number"] else
                     [f"{row['number'][0]:.1f}…{row['number'][1]:.1f}"], "default": row["default"]})
    return rows


if __name__ == "__main__":
    print(ps1_block())
