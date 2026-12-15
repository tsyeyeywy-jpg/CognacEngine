"""Cognac Launcher backend: the page "Подбор настроек" (settings picked for this PC and for what the player wants).

    hardware    the one account of this PC (backend/hardware.py pc, made by backend/machine.py): every adapter, the one
                the calculation is for (a selector on a PC with several), the one the runtime really used, processor,
                memory, monitor, drives, and what the active runtime can do. Shown as it is, always.
    by hand     a configuration the player names himself (a card of the list, or a class and its memory; processor,
                RAM): it drives the calculation, while the detected hardware stays on the page beside it.
    the wish    goal (Плавность, Баланс, Качество), output (1080p, 1440p, 4K) and the frame cap wanted.
    the plan    machine.recommend for that adapter, memory, output and goal, within what the active runtime takes:
                console profile, render scale, upscaler, textures, filtering, effects (the profile) and the frame
                cap. Shown as changes old -> new, each with its reason; the player ticks what to take. Frame
                generation is never turned ON by a plan; Frame Warp and Neural Rendering are never touched (they
                are switches of their own). The frame cap is a target and is never shown as a measurement.
    apply/undo  the ticked changes are written through backend/runtimes.py (cognac-settings.json of the active
                package); what the file held before is kept once (one undo); a plan can be kept as a named profile.
    the check   "Проверка запуска": for every setting what the page shows, what the file holds, what the start will
                give the runtime (the variable, the argument or the option line; what is NOT passed and why; what
                user.env leaves standing), the output and the render size that reach Cognac.exe, the command itself
                (a preview: nothing is started), and after a run what the runtime's own log says it was given.

Routes: GET /api/tuning/state[?refresh=1], /launch-check; POST /api/tuning/wish, /manual, /select, /apply, /undo,
/save-profile, /profile/apply, /profile/delete. Everything that writes the package takes `confirm: true` and is
refused in preview (the package's settings are not the launcher's own). The texts are Russian, as the Cognac pages
are. Standard library only.
"""
from __future__ import annotations

import importlib.util
import os
import re
import sys
import time
import traceback


def _common():
    """backend/common.py under the one name every module shares (`python -I` leaves this folder off sys.path)."""
    module = sys.modules.get("cognac_common")
    if module is None:
        path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "common.py")
        spec = importlib.util.spec_from_file_location("cognac_common", path)
        module = importlib.util.module_from_spec(spec)
        sys.modules["cognac_common"] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            sys.modules.pop("cognac_common", None)
            raise
    return module


common = _common()
ApiError = common.ApiError
HERE = os.path.dirname(os.path.abspath(__file__))
machine = common.load_by_path("cognac_machine", os.path.join(HERE, "machine.py"))
features = common.load_by_path("cognac_features", os.path.join(HERE, "features.py"))

FILE = "tuning"             # <settings folder>\tuning.json (the adapter and the monitor chosen are hardware.py's keys)
SAVED_MOST = 20
NAME_RX = re.compile(r"[0-9A-Za-zА-Яа-яЁё][0-9A-Za-zА-Яа-яЁё _.()+-]{0,39}")
LABELS = {"profile": "Профиль графики (эффекты)", "console": "Профиль консоли", "output": "Разрешение вывода",
          "scale": "Масштаб рендера", "upscaler": "Масштабирование", "preset": "Модель DLSS", "sharp": "Резкость",
          "af": "Фильтрация текстур", "fg": "Генерация кадров", "cap": "Лимит FPS (цель)", "mips": "Кэш текстур",
          "texture_detail": "Детализация текстур", "mode": "Окно игры", "hdr": "HDR10", "vsync": "Вертикальная синхронизация",
          "tearing": "Разрывы кадра", "pacing": "Равномерная подача кадров", "controls": "Устройство ввода",
          "prompts": "Подсказки кнопок", "triggers": "Адаптивные триггеры", "mods": "Моды", "intro": "Заставка",
          "warm": "Прогрев по индексу"}
# Which of a plan's reasons explains a changed key.
WHY = {"profile": ("profile", "basis"), "scale": ("scale", "basis"), "upscaler": ("upscaler",), "preset": ("upscaler",),
       "mips": ("mips", "textures", "basis"), "texture_detail": ("textures", "basis"), "console": ("ram",),
       "af": ("basis",), "sharp": ("basis",)}
WHY_FIXED = {"output": "Разрешение вывода — ваш выбор цели; подбор его сам не меняет.",
             "cap": "Лимит FPS — ваша цель, а не результат замера.",
             "fg": "Подбор не включает генерацию кадров: эталон и замеры сделаны без неё. Это отдельный "
                   "переключатель — снимите галочку, чтобы оставить как есть."}
SEPARATE = ("fg", "fg_gen", "frame_warp", "neural")      # shown on the page as switches of their own


def value_text(key: str, value: object, values: dict | None = None) -> str:
    """A setting's value in words, as the pages say it."""
    if value is None:
        return "—"
    text = str(value)
    values = values or {}
    if key == "profile":
        return machine.PROFILE_NAMES.get(text, "Metro+ 2К (на проверку)" if text == "metro-plus" else text)
    if key == "console":
        return {"series-s": "Series S", "series-x": "Series X"}.get(text, text)
    if key == "output":
        return f"{text.replace('x', '×')} ({machine.OUTPUT_NAMES.get(text, text)})"
    if key == "scale":
        size = features.render_size(values.get("output", ""), text)
        return text.replace(".", ",") + (f" ({size.replace('x', '×')})" if size else "")
    if key == "upscaler":
        return {"dlss": "DLSS", "fsr": "FSR", "off": "Масштабирование игры"}.get(text, text)
    if key in ("sharp",):
        return text.replace(".", ",")
    if key == "af":
        return text.replace("x", "×")
    if key == "cap":
        return f"{text} кадров/с"
    if key == "mips":
        return f"{text} МиБ"
    if key in features.ROWS:
        return features.VALUE_NAMES.get(key, features.ON_OFF).get(text, text)
    if text in ("0", "1") and key in ("hdr", "vsync", "tearing", "pacing", "triggers", "mods", "intro", "warm"):
        return "Вкл" if text == "1" else "Выкл"
    return {"borderless": "Без рамки", "windowed": "В окне", "auto": "Авто", "mnk": "Клавиатура", "pad": "Геймпад",
            "keys": "Клавиши", "xbox": "Xbox", "playstation": "PlayStation"}.get(text, text)


def _module(ctx, name: str, title: str):
    module = ctx.module(name)
    if module is None:
        raise ApiError(f"Раздел «{title}» не загрузился: подбор настроек без него не работает.", status=503)
    return module


def load(ctx) -> dict:
    """tuning.json as this module keeps it: {adapter, display (hardware.py's), manual, wish, undo, saved}."""
    data = ctx.read_json(FILE, {})
    data = data if isinstance(data, dict) else {}
    wish = data.get("wish") if isinstance(data.get("wish"), dict) else {}
    manual = data.get("manual") if isinstance(data.get("manual"), dict) else None
    saved = data.get("saved") if isinstance(data.get("saved"), dict) else {}
    undo = data.get("undo") if isinstance(data.get("undo"), dict) and isinstance(data["undo"].get("values"), dict) else None
    return {"adapter": data.get("adapter") if isinstance(data.get("adapter"), str) else None,
            "display": data.get("display") if isinstance(data.get("display"), str) else None,
            "manual": manual, "undo": undo,
            "wish": {"goal": wish.get("goal") if wish.get("goal") in machine.GOALS else "quality",
                     "target": wish.get("target") if wish.get("target") in machine.OUTPUTS else None,
                     "fps_cap": wish.get("fps_cap") if wish.get("fps_cap") in machine.CAPS else None},
            "saved": {name: entry for name, entry in saved.items()
                      if isinstance(name, str) and isinstance(entry, dict) and isinstance(entry.get("values"), dict)}}


def _change(ctx, **keys) -> None:
    ctx.update_json(FILE, {}, lambda data: (data if isinstance(data, dict) else {}).update(keys))


def manual_view(manual: dict | None) -> dict:
    """The configuration named by hand, as the page shows it, with the lists it is picked from."""
    manual = manual or {}
    cards = [{"value": name, "label": machine.short_name(name), "class": cls, "vram": list(sizes)}
             for name, cls, sizes in machine.MANUAL_CARDS]
    return {"enabled": bool(manual.get("enabled")), "card": manual.get("card"), "class": manual.get("class"),
            "vram_gb": manual.get("vram_gb"), "cpu": manual.get("cpu"), "ram_gb": manual.get("ram_gb"),
            "lists": {"cards": cards,
                      "classes": [{"value": cls, "label": machine.CLASS_NAMES[cls]} for cls in machine.MANUAL_CLASSES],
                      "vram": list(machine.MANUAL_VRAM), "ram": list(machine.MANUAL_RAM),
                      "cpu": [{"value": f"{cores}/{threads}", "label": f"{cores} ядер / {threads} потоков"}
                              for cores, threads in machine.MANUAL_CPUS],
                      "resolution": [{"value": key, "label": machine.OUTPUT_NAMES[value]}
                                     for key, value in machine.OUTPUTS.items()]}}


def _measured(ctx) -> dict:
    """What was measured, apart from any target: the newest run of this launcher that reached the game and has a
    frame rate of its scene (the run history). Never a cap, never a product of a multiplier."""
    runner = ctx.module("runner")
    history = []
    if runner is not None and hasattr(runner, "history"):
        try:
            history = runner.history(ctx) or []
        except Exception:   # the history is another module's file: without it nothing was measured
            traceback.print_exc()
    for run in reversed(history):
        scene = run.get("scene") if isinstance(run, dict) else None
        fps = scene.get("fps") if isinstance(scene, dict) else None
        if isinstance(fps, (int, float)) and fps > 0:
            made = bool((run.get("describe") or {}).get("frame_gen"))
            return {"available": True, "fps": round(float(fps), 1), "when": run.get("when"),
                    "profile": run.get("profile_name"), "frame_generation": made,
                    "text": f"Последний замер: {str(round(float(fps), 1)).replace('.', ',')} кадров/с в сцене "
                            "(журнал запусков лаунчера)"
                            + (" — это базовый FPS игры; кадры генерации в него не входят." if made else ".")}
    return {"available": False, "fps": None, "when": None, "profile": None, "frame_generation": False,
            "text": "Замеров нет: запустите игру — FPS сцены покажет страница «Мониторинг». Лимит FPS ниже — это "
                    "цель, а не результат."}


def build_plan(pc: dict, settings: dict, data: dict) -> dict:
    """The plan for one wish: machine.recommend for the adapter the calculation is for (the one named by hand, else
    the selected one), as changes against the settings the active runtime holds now."""
    manual = data.get("manual") or {}
    by_hand = bool(manual.get("enabled"))
    values_now = settings.get("values") or {}
    runtime = pc.get("runtime") or {"active": False}
    if by_hand:
        adapter = machine.manual_adapter(manual.get("card"), manual.get("class"), manual.get("vram_gb"))
        ram = manual.get("ram_gb") if manual.get("ram_gb") in machine.MANUAL_RAM else (pc.get("ram") or {}).get("total_gb")
        cpu = str(manual.get("cpu") or "")
        threads = int(cpu.split("/")[1]) if re.fullmatch(r"\d+/\d+", cpu) else (pc.get("cpu") or {}).get("threads")
    else:
        adapter = pc.get("adapter")
        ram = (pc.get("ram") or {}).get("total_gb")
        threads = (pc.get("cpu") or {}).get("threads")
    wish = data["wish"]
    held = values_now.get("output")
    held = machine.NEAREST_OUTPUT.get(held, held)       # (a size no runtime has: the plan is for the nearest one)
    target = wish["target"] or next((key for key, value in machine.OUTPUTS.items() if value == held), None)
    cap = wish["fps_cap"] if wish["fps_cap"] is not None else (
        int(values_now["cap"]) if str(values_now.get("cap", "")).isdigit() else None)
    advice = machine.recommend(adapter, ram, target, runtime, goal=wish["goal"], fps_cap=cap,
                               display=pc.get("display"), cpu_threads=threads)
    reasons = {reason["key"]: reason for reason in advice["reasons"]}
    after = {**values_now, **advice["values"]}
    changes = []
    for key, new in advice["values"].items():
        old = values_now.get(key)
        if old == new:
            continue
        why = WHY_FIXED.get(key) or next((reasons[name]["text"] for name in WHY.get(key, ("basis",)) if name in reasons), "")
        if key == "output":
            why = machine.output_missing(old) or why
        changes.append({"key": key, "label": LABELS.get(key) or (features.ROWS[key]["label"] if key in features.ROWS else key),
                        "old": old, "old_text": value_text(key, old, values_now), "new": new,
                        "new_text": value_text(key, new, after), "why": why, "restart": True,
                        "optional": key in SEPARATE})
    return {"label": advice["label"], "basis": advice["basis"], "measured_basis": advice["measured"],
            "adapter": {key: (adapter or {}).get(key) for key in ("id", "name", "model", "class_name", "kind_name",
                                                                  "vram_gb", "source")} if adapter else None,
            "by_hand": by_hand, "ram_gb": ram, "threads": threads, "goal": advice["goal"], "goal_name": advice["goal_name"],
            "target": target, "output": advice["output"], "output_name": advice["output_name"],
            "values": advice["values"], "changes": changes, "reasons": advice["reasons"], "warnings": advice["warnings"],
            "prompt": advice["prompt"], "fps_cap": advice["fps_cap"], "summary": advice["summary"],
            "restart_note": "Все значения читаются при старте игры: они подействуют со следующего запуска.",
            "render": features.render_size(after.get("output", ""), after.get("scale", "1"))
            if after.get("upscaler") != "off" else None}


def answer(ctx, refresh: bool = False) -> dict:
    """GET /api/tuning/state: everything the page shows."""
    hardware = _module(ctx, "hardware", "Оборудование")
    runtimes = _module(ctx, "runtimes", "Рантайм")
    data = load(ctx)
    settings = runtimes._ve_settings(ctx)
    wish = data["wish"]
    target = wish["target"]
    pc = hardware.pc(ctx, refresh=refresh, target=target)
    plan = build_plan(pc, settings, data) if settings.get("active") else None
    undo = data["undo"]
    if undo and settings.get("active") and os.path.normcase(str(undo.get("root"))) != os.path.normcase(settings["root"]):
        undo = dict(undo, other_runtime=True)
    running = bool(ctx.game_running()) if hasattr(ctx, "game_running") else False
    values_now = settings.get("values") or {}
    return {"active": bool(settings.get("active")), "can_write": bool(ctx.can_run and not ctx.isolated),
            "game_running": running, "pc": pc, "manual": manual_view(data["manual"]),
            "wish": {"goal": wish["goal"], "target": plan["target"] if plan else target,
                     "fps_cap": wish["fps_cap"] if wish["fps_cap"] is not None else (
                         int(values_now["cap"]) if str(values_now.get("cap", "")).isdigit() else None),
                     "goals": [{"value": goal, "label": machine.GOAL_NAMES[goal]} for goal in reversed(machine.GOALS)],
                     "targets": [{"value": key, "label": machine.OUTPUT_NAMES[value]} for key, value in machine.OUTPUTS.items()],
                     "caps": [{"value": cap, "label": f"{cap}"} for cap in machine.CAPS]},
            "plan": plan, "current": values_now, "measured": _measured(ctx),
            "undo": ({"when": undo.get("when"), "label": undo.get("label"), "other_runtime": bool(undo.get("other_runtime")),
                      "changes": [{"key": key, "label": LABELS.get(key, key), "now_text": value_text(key, values_now.get(key), values_now),
                                   "back_text": value_text(key, value, undo["values"])}
                                  for key, value in undo["values"].items() if values_now.get(key) != value and key in values_now]}
                     if undo else None),
            "saved": [{"name": name, "when": entry.get("when"), "label": entry.get("label"),
                       "summary": machine.summary(entry["values"])} for name, entry in sorted(data["saved"].items())],
            "separate": [row for row in settings.get("optional") or [] if row["key"] in SEPARATE],
            "file": settings.get("file"), "runtime": {"label": (pc.get("runtime") or {}).get("label"),
                                                      "experimental": (pc.get("runtime") or {}).get("experimental"),
                                                      "features": settings.get("features") or [],
                                                      "root": settings.get("root")}}


# ---------------------------------------------------------------- what the player sets

def set_wish(ctx, body: dict) -> dict:
    wish = dict(load(ctx)["wish"])
    if "goal" in body:
        wish["goal"] = common.arg_choice(body, "goal", machine.GOALS)
    if "target" in body:
        wish["target"] = common.arg_choice(body, "target", tuple(machine.OUTPUTS))
    if "fps_cap" in body:
        wish["fps_cap"] = common.arg_int(body, "fps_cap", lo=1, hi=1000)
        if wish["fps_cap"] not in machine.CAPS:
            wish["fps_cap"] = machine.cap_for(wish["fps_cap"])
    _change(ctx, wish=wish)
    return answer(ctx)


def set_manual(ctx, body: dict) -> dict:
    """The configuration named by hand: {enabled, card | class, vram_gb, cpu ("cores/threads"), ram_gb}."""
    enabled = common.arg_bool(body, "enabled", False)
    manual = {"enabled": enabled}
    card = common.arg_str(body, "card", "", max_len=80)
    cards = {name: sizes for name, _cls, sizes in machine.MANUAL_CARDS}
    if card:
        if card not in cards:
            raise ApiError("Такой видеокарты нет в списке: выберите «Моей модели нет» и укажите класс и память.", status=400)
        manual["card"] = card
        vram = body.get("vram_gb")
        manual["vram_gb"] = vram if vram in cards[card] else cards[card][0]
    else:
        manual["class"] = common.arg_choice(body, "class", machine.MANUAL_CLASSES, "unknown")
        vram = body.get("vram_gb")
        manual["vram_gb"] = vram if vram in machine.MANUAL_VRAM else None
    cpu = common.arg_str(body, "cpu", "", max_len=12)
    manual["cpu"] = cpu if cpu in {f"{c}/{t}" for c, t in machine.MANUAL_CPUS} else None
    ram = body.get("ram_gb")
    manual["ram_gb"] = ram if ram in machine.MANUAL_RAM else None
    _change(ctx, manual=manual)
    return answer(ctx)


def select(ctx, body: dict) -> dict:
    _module(ctx, "hardware", "Оборудование").select_pc(ctx, body)
    return answer(ctx)


def _confirmed(body: dict, what: str) -> None:
    if body.get("confirm") is not True:
        raise ApiError(f"{what}: действие не подтверждено.", status=400)


def apply(ctx, body: dict, force: bool = False) -> dict:
    """The ticked changes of the plan, written; what the file held is kept for one undo. (`force`: the tests' own
    write into a made-up package of an isolated settings folder; a route never gives it.)"""
    _confirmed(body, "Применение настроек")
    runtimes = _module(ctx, "runtimes", "Рантайм")
    now = answer(ctx)
    if not now["active"] or not now["plan"]:
        raise ApiError("Сначала выберите рантайм Cognac: подбор меняет его настройки.", status=409)
    wanted = body.get("keys")
    changes = [c for c in now["plan"]["changes"]
               if wanted is None or (isinstance(wanted, list) and c["key"] in wanted)]
    if not changes:
        raise ApiError("Менять нечего: настройки уже такие, или ни одна строка не отмечена.", status=409)
    before = dict(now["current"])
    runtimes._ve_settings(ctx, {c["key"]: c["new"] for c in changes}, force=force)
    _change(ctx, undo={"when": time.time(), "values": before, "root": now["runtime"]["root"], "label": now["plan"]["label"]})
    ctx.changed("tuning")
    return answer(ctx)


def undo(ctx, body: dict, force: bool = False) -> dict:
    """The settings as they were before the last apply (one step)."""
    _confirmed(body, "Возврат прежних настроек")
    runtimes = _module(ctx, "runtimes", "Рантайм")
    kept = load(ctx)["undo"]
    settings = runtimes._ve_settings(ctx)
    if not kept:
        raise ApiError("Возвращать нечего: подбор ещё ничего не применял.", status=409)
    if not settings.get("active") or os.path.normcase(str(kept.get("root"))) != os.path.normcase(settings["root"]):
        raise ApiError("Прежние настройки сохранены для другого рантайма: сначала сделайте его активным.", status=409)
    back = {key: value for key, value in kept["values"].items()
            if key in settings["choices"] and value in settings["choices"][key] and settings["values"].get(key) != value}
    if back:
        runtimes._ve_settings(ctx, back, force=force)
    _change(ctx, undo=None)
    ctx.changed("tuning")
    return answer(ctx)


def save_profile(ctx, body: dict) -> dict:
    """The plan's values kept under a name (the launcher's own file: nothing of the package is written)."""
    name = common.arg_str(body, "name", max_len=40)
    if NAME_RX.fullmatch(name) is None:
        raise ApiError("Имя профиля: буквы, цифры, пробел и знаки _ . ( ) + -, до 40 символов.", status=400)
    now = answer(ctx)
    if not now["plan"]:
        raise ApiError("Сначала выберите рантайм Cognac.", status=409)
    saved = load(ctx)["saved"]
    twin = next((other for other in saved if other.casefold() == name.casefold()), None)
    if twin is None and len(saved) >= SAVED_MOST:
        raise ApiError(f"Сохранено уже {SAVED_MOST} профилей: удалите ненужный.", status=409)
    saved.pop(twin, None)
    saved[name] = {"values": {**{k: v for k, v in now["current"].items() if k in now["plan"]["values"]},
                              **now["plan"]["values"]},
                   "when": time.time(), "label": now["plan"]["label"], "goal": now["plan"]["goal"], "target": now["plan"]["target"]}
    _change(ctx, saved=saved)
    return answer(ctx)


def _saved(ctx, body: dict) -> tuple[str, dict, dict]:
    name = common.arg_str(body, "name", max_len=40)
    saved = load(ctx)["saved"]
    if name not in saved:
        raise ApiError("Такого сохранённого профиля нет.", status=404)
    return name, saved[name], saved


def apply_profile(ctx, body: dict, force: bool = False) -> dict:
    _confirmed(body, "Применение профиля")
    runtimes = _module(ctx, "runtimes", "Рантайм")
    _name, entry, _all = _saved(ctx, body)
    settings = runtimes._ve_settings(ctx)
    if not settings.get("active"):
        raise ApiError("Сначала выберите рантайм Cognac.", status=409)
    patch = {key: value for key, value in entry["values"].items()
             if key in settings["choices"] and value in settings["choices"][key] and settings["values"].get(key) != value}
    skipped = [key for key, value in entry["values"].items()
               if key not in settings["choices"] or value not in settings["choices"][key]]
    if patch:
        before = dict(settings["values"])
        runtimes._ve_settings(ctx, patch, force=force)
        _change(ctx, undo={"when": time.time(), "values": before, "root": settings["root"], "label": entry.get("label")})
        ctx.changed("tuning")
    out = answer(ctx)
    out["skipped"] = [LABELS.get(key, key) for key in skipped]
    return out


def delete_profile(ctx, body: dict) -> dict:
    _confirmed(body, "Удаление профиля")
    name, _entry, saved = _saved(ctx, body)
    saved.pop(name)
    _change(ctx, saved=saved)
    return answer(ctx)


# ---------------------------------------------------------------- the launch check

def launch_check(ctx) -> dict:
    """What the page shows, what the file holds, and what a start gives the runtime: nothing is started."""
    runtimes = _module(ctx, "runtimes", "Рантайм")
    settings = runtimes._ve_settings(ctx)
    if not settings.get("active"):
        return {"active": False, "text": "Активный рантайм — не пакет Cognac: его команду запуска показывает страница "
                                         "«Играть», а настройки — «Графика»."}
    root = settings["root"]
    file = runtimes._ve_file(root)
    declared = settings["features"]
    shown, raw = settings["values"], file["raw"]
    expected = features.predict(raw, declared, False, root)
    problems = [{"stage": p.get("stage"), "text": str(common.localize(p.get("text"))), "fix": str(common.localize(p.get("fix") or ""))}
                for p in runtimes.preflight(ctx)]
    command, words, notes = None, [], list(expected["notes"])
    if not problems:
        try:
            plan = runtimes.launch_plan(ctx)
            command, words, notes = [str(word) for word in plan["argv"]], list(plan.get("set") or []), list(plan.get("notes") or [])
            expected = plan.get("expected") or expected
        except ApiError as err:
            problems.append({"stage": "start", "text": err.message, "fix": ""})
    script = runtimes._ve_script(root) if hasattr(runtimes, "_ve_script") else None
    if not features.script_same(script):
        # An older package, or a runtime with a launch script of its own (Cognac Next): the command is exact, what
        # the script makes of the settings is worked out by this launcher's table.
        notes.append("У этой сборки рантайма своя версия скрипта запуска (bin\\launch.ps1): команда показана точно, а "
                     "переменные и строки в таблице — расчёт по таблице лаунчера; в деталях скрипт может поступить иначе.")
    hardware = ctx.module("hardware")
    log = (hardware.pc(ctx).get("log") if hardware is not None and hasattr(hardware, "pc") else None) or {}
    then = log.get("switches") or {}
    lines = {text.split(" = ")[0]: text for _section, text in expected["options"]}
    rows = []

    def add(key: str, label: str, to: str | None, passed: str | None, why: str = "", variable: str | None = None,
            value: str | None = None) -> None:
        in_file = raw.get(key)
        refused = next((r for r in settings["file"]["refused"] if r["key"] == key), None)
        state = "ok"
        if refused is not None:
            state, why = "differs", (f"В файле значение не из списка ({refused['value']}): страница показывает значение по "
                                     "умолчанию, а запуск с таким файлом остановится.")
        elif why and to is not None:
            state = "off" if passed is None else "differs"      # (passed on, and the runtime does nothing with it)
        last = then.get(variable) if variable else None
        rows.append({"key": key, "label": label, "page": shown.get(key), "page_text": value_text(key, shown.get(key), shown),
                     "file": in_file if refused is None else refused["value"],
                     "file_text": (value_text(key, in_file, raw) if in_file is not None else "нет в файле (по умолчанию)")
                     if refused is None else str(refused["value"]),
                     "to": to, "start": passed, "why": why, "state": state,
                     "last": last, "last_state": (None if not then or variable is None else
                                                  ("ok" if last == value else "differs"))})

    add("profile", LABELS["profile"], "файл настроек игры", "tools\\presets\\" + expected["preset"])
    add("console", LABELS["console"], "аргумент", "--console series-s" if "--console" in expected["arguments"]
        else "без --console (Series X)")
    add("intro", LABELS["intro"], "аргумент", "показывается" if "-skipToIIS" not in expected["arguments"] else "-skipToIIS")
    for key, variable, _make in features.BASE:
        value = expected["env"].get(variable)
        add(key, LABELS.get(key, key), variable, f"{variable}={value}" if value is not None else None,
            ((machine.output_missing(value) or "") if key == "output" else "") if value is not None
            else "переменная не задаётся при этом значении", variable, value)
    by_note = {note.split("=")[0]: note for note in notes}
    for row in features.OPTIONAL:
        key = row["key"]
        if key == "fg_gen" and shown.get("fg") == "off":
            continue
        relevant = key in raw or shown.get(key) != row["default"] or not row["needs"]
        if not relevant:
            continue
        if row["kind"] == "line":
            text = lines.get(row["option"])
            add(key, row["label"], "строка файла настроек игры", text,
                "" if text else ("ключа нет в файле: остаётся строка профиля" if key not in raw else by_note.get(key, "рантайм не объявляет эту строку")))
        elif row["kind"] == "lines":
            got = [line for line in row["lines"] if line.split(" = ")[0] in lines]
            add(key, row["label"], "строки файла настроек игры", "; ".join(got) or None, "" if got else "выключено")
        else:
            value = expected["env"].get(row["env"])
            add(key, row["label"], row["env"], f"{row['env']}={value}" if value is not None else None,
                "" if value is not None else by_note.get(key, "выключено: переменная не задаётся"), row["env"], value)
    size = expected.get("render")
    last = None
    if log:
        first = (log.get("upscaler") or {}).get("first")
        compared = [row for row in rows if row["last_state"] is not None]
        last = {"when": log.get("when"), "path": log.get("path"), "build": log.get("build"),
                "resolution": log.get("resolution"), "render": first.get("render") if first else None,
                "upscaler": first.get("name") if first else None, "console": log.get("console"),
                "matches": sum(1 for row in compared if row["last_state"] == "ok"), "total": len(compared),
                "differs": [{"label": row["label"], "now": row["start"], "then": row["last"]}
                            for row in compared if row["last_state"] == "differs"]}
    scale = str(shown.get("scale", "")).replace(".", ",")
    missing = machine.output_missing(expected.get("output"))
    return {"active": True, "root": root, "rows": rows, "output": expected.get("output"), "render": size,
            "effective": missing or (f"До Cognac.exe дойдёт: вывод {str(expected.get('output')).replace('x', '×')}, "
                                     + (f"рендер {size.replace('x', '×')} (масштаб {scale}, {value_text('upscaler', shown.get('upscaler'))})"
                                        if size else "рендер игры (масштабирование выключено)") + "."),
            "mode": "Запуск из лаунчера всегда идёт в режиме профиля (-CognacMode): значения берутся из "
                    "cognac-settings.json и побеждают user.env.",
            "command": command, "set": words, "preset": expected["preset"],
            "options": [text for _section, text in expected["options"]], "problems": problems, "notes": notes,
            "user_env": {"own": expected.get("own") or {}, "overridden": expected.get("overridden") or {},
                         "user_ps1": bool(expected.get("user_ps1"))},
            "file": settings["file"], "last": last, "can_run": bool(ctx.can_run)}


# ---------------------------------------------------------------- routes

def routes(ctx) -> dict:
    """(METHOD, "/api/tuning/<action>") -> handler(body) -> dict."""
    return {
        ("GET", "/api/tuning/state"): lambda query: answer(ctx, refresh=common.arg_bool(query, "refresh", False)),
        ("GET", "/api/tuning/launch-check"): lambda _query: launch_check(ctx),
        ("POST", "/api/tuning/wish"): lambda body: set_wish(ctx, body),
        ("POST", "/api/tuning/manual"): lambda body: set_manual(ctx, body),
        ("POST", "/api/tuning/select"): lambda body: select(ctx, body),
        ("POST", "/api/tuning/apply"): lambda body: apply(ctx, body),
        ("POST", "/api/tuning/undo"): lambda body: undo(ctx, body),
        ("POST", "/api/tuning/save-profile"): lambda body: save_profile(ctx, body),
        ("POST", "/api/tuning/profile/apply"): lambda body: apply_profile(ctx, body),
        ("POST", "/api/tuning/profile/delete"): lambda body: delete_profile(ctx, body),
    }


def state(ctx) -> dict:
    """This module's part of GET /api/state: one small file."""
    data = load(ctx)
    return {"undo": data["undo"] is not None, "manual": bool((data["manual"] or {}).get("enabled")),
            "goal": data["wish"]["goal"], "saved": len(data["saved"])}
