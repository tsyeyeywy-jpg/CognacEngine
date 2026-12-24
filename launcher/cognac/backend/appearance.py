"""Cognac Launcher backend: the launcher's own preferences, the folders and the About information
(owner: SETTINGS).

    prefs       <settings folder>\\appearance.json: accent, motion, background (and the picture chosen for it),
                interface scale, compact rail, the Windows notification at the end of the shader compile
    folders     game_dir, data_dir and mods_dir of the core's launcher.json (shared with the first launcher), set
                only through the system's folder dialog: a path never comes from the page
    about       the launcher's version, the checkout's commit, the runtime's build facts, the credits (read at run
                time from d3d12/README.md and the core's ABOUT) and the licence (the repository's LICENSE)

state(ctx) gives the shell what it applies at boot (CONTRACT.md "What the shell reads from /api/state"):
{accent, motion, background, background_url, ui_scale} plus this module's own keys (compact, notify_shaders,
background_choice). start(ctx) runs a small watcher of the runner's "run" events (ctx.bus.last, once a second) that
tells every open page when a long shader compile has ended (notify_shaders). Standard library only; runs under
`python -I`.
"""
from __future__ import annotations

import ctypes
import glob
import importlib.util
import os
import platform
import re
import sys
import threading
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
Msg, tr, pl = common.Msg, common.tr, common.pl

VERSION = common.VERSION
PREFS_FILE = "appearance"

ACCENTS = ("cognac", "violet", "pink", "cyan", "green", "orange", "gold", "red", "blue")
ACCENT_NAMES = {"cognac": Msg('Cognac'), "violet": Msg('Purple'), "pink": Msg('Pink'), "cyan": Msg('Turquoise'), "green": Msg('Green'),
                "orange": Msg('Orange'), "gold": Msg('Gold'), "red": Msg('Red'), "blue": Msg('Blue')}
# What the user picks; state() turns it into the shell's {background, background_url}.
BACKGROUNDS = ("banner", "glow", "dusk", "plain", "picture")
BACKGROUND_NAMES = {"banner": Msg('COGNAC banner'), "glow": Msg('Twilight glow'), "dusk": Msg('Sunset'),
                    "plain": Msg('Dark background'), "picture": Msg('Your own picture')}
BANNER_URL = "/img/banner.svg"          # ART's own drawing, served from web/img
PICTURE_URL = "/media/appearance/background"
UI_SCALES = (0.9, 1.0, 1.1, 1.25, 1.5)  # the shell accepts 0.8..1.5 (--ui-scale)

STYLE_CHOICES = {
    "theme": ("copper", "graphite", "ocean", "forest", "ember", "vice", "amethyst", "black", "wine"),
    "button_shape": ("soft", "square", "pill"),
    "button_fill": ("solid", "outline", "tint"),
}
COLOUR_KEYS = ("custom_color", "button_color")
DEFAULTS: dict = {
    **{key: choices[0] for key, choices in STYLE_CHOICES.items()},
    "custom_color": "", "button_color": "",
    "accent": "cognac",
    "motion": "on",
    "background": "banner",
    "picture": "",              # the picture chosen with the file dialog (a path of this PC, never from the page)
    "ui_scale": 1.0,
    "compact": False,           # the rail as icons only at any width (the shell: html[data-rail="compact"])
    "notify_shaders": True,     # a message in the launcher when a long shader compile of a start has ended
    "language": "en",           # the interface's language (backend/i18n.py LANGUAGES); start() makes it Windows' own
}

# The checks of launcher/serve.py (sniff, picture_type): a picture is a PNG, JPEG or WebP by its first bytes, under
# 40 MB, with a picture's name. Nothing else is ever served as the background.
MAX_PICTURE = 40 * 1024 * 1024
PICTURE_EXTENSIONS = (".png", ".jpg", ".jpeg", ".webp")
PICTURE_KINDS = ((Msg('Pictures'), "*.png *.jpg *.jpeg *.webp"),)

FOLDERS = ("game_dir", "data_dir", "mods_dir")
FOLDER_TITLES = {"game_dir": Msg('Game folder'), "data_dir": Msg('Data folder'), "mods_dir": Msg('Mods folder')}
DLSS_DLL = os.path.join("d3d12", "nvidia-sdk", "DLSS", "lib", "Windows_x86_64", "rel", "nvngx_dlss.dll")
BUILDS = ("play", "diag")

UNOFFICIAL = (Msg("Cognac Launcher is an unofficial community project. It is not affiliated with, endorsed or supported by the game's publisher. The names of the game and platforms appear here only as text: to say what the launcher works with."))
WHAT_IT_IS = [
    Msg('The launcher runs your own copy of the Xbox Series game on this PC through the Leonida Continued runtime (a compatibility layer, d3d12): it chooses settings, shows preparation progress and measurements, keeps mods and saves.'),
    Msg('There is not a single game file in the launcher or the repository: no archives, no executables, no shaders, no textures. You point to the game yourself — the folder with your copy.'),
    Msg('The launcher downloads nothing and does not go online: no updates, no accounts, no cloud, no telemetry. The only exception is the DLSS files from NVIDIA\'s GitHub, and only with your button on the "Tools" page after confirmation.'),
    Msg("The launcher's server listens only on 127.0.0.1: it answers only requests from this PC that carry this run's token, and rejects requests from other sites."),
]
LICENCE_ID = "GPL-3.0-or-later"
LICENCE_NOTICE = (Msg('The launcher is part of Leonida Continued and is distributed under the GNU General Public License version 3 or (at your option) any later version. The program comes with no warranty of any kind. The full license text is in the LICENSE file at the repository root.'))

_lock = threading.RLock()
_facts_cache: dict = {}


# ---------------------------------------------------------------- the preferences

def normalise(data: object) -> dict:
    """The defaults with every valid value of `data` laid over them; a value of the wrong type or out of range is
    dropped (the default stays)."""
    prefs = dict(DEFAULTS)
    if not isinstance(data, dict):
        return prefs
    for key, choices in STYLE_CHOICES.items():
        if data.get(key) in choices:
            prefs[key] = data[key]
    for key in COLOUR_KEYS:
        if isinstance(data.get(key), str) and re.fullmatch(r"#[0-9a-fA-F]{6}", data[key]):
            prefs[key] = data[key].lower()
    if data.get("accent") in ACCENTS:
        prefs["accent"] = data["accent"]
    motion = data.get("motion")
    if isinstance(motion, bool):
        prefs["motion"] = "on" if motion else "off"
    elif motion in ("on", "off"):
        prefs["motion"] = motion
    if data.get("background") in BACKGROUNDS:
        prefs["background"] = data["background"]
    if isinstance(data.get("picture"), str) and len(data["picture"]) < 1024:
        prefs["picture"] = data["picture"].strip()
    scale = data.get("ui_scale")
    if isinstance(scale, (int, float)) and not isinstance(scale, bool):
        nearest = min(UI_SCALES, key=lambda s: abs(s - float(scale)))
        if abs(nearest - float(scale)) < 1e-6:
            prefs["ui_scale"] = nearest
    for key in ("compact", "notify_shaders"):
        if isinstance(data.get(key), bool):
            prefs[key] = data[key]
    if isinstance(data.get("language"), str) and data["language"] in common.LANGUAGES:
        prefs["language"] = data["language"]
    if prefs["background"] == "picture" and not prefs["picture"]:
        prefs["background"] = DEFAULTS["background"]
    return prefs


def load(ctx) -> dict:
    """The preferences as kept (normalised)."""
    return normalise(ctx.read_json(PREFS_FILE, {}))


def save(ctx, prefs: dict) -> dict:
    """Writes the preferences (normalised) and returns them."""
    kept = normalise(prefs)
    ctx.write_json(PREFS_FILE, kept)
    return kept


def sniff(head: bytes) -> str | None:
    """image/png, image/jpeg or image/webp from a file's first 12 bytes; None for anything else."""
    if head.startswith(b"\x89PNG\r\n\x1a\n"):
        return "image/png"
    if head.startswith(b"\xff\xd8\xff"):
        return "image/jpeg"
    if head[:4] == b"RIFF" and head[8:12] == b"WEBP":
        return "image/webp"
    return None


def picture_type(path: str) -> str | None:
    """The type of a file with a picture's name that is one by its bytes and is not over MAX_PICTURE; None for
    anything else."""
    return picture_check(path)[0]


def picture_check(path: str) -> tuple[str | None, str]:
    """(type, "") for a usable picture; (None, why) in Russian otherwise."""
    if not path:
        return None, Msg('No picture chosen.')
    if os.path.splitext(path)[1].lower() not in PICTURE_EXTENSIONS:
        return None, Msg('Only PNG, JPEG and WebP files are accepted.')
    try:
        size = os.path.getsize(path)
    except OSError:
        return None, Msg('The picture file is no longer there.')
    if size <= 0:
        return None, Msg('The picture file is empty.')
    if size > MAX_PICTURE:
        return None, tr('The picture is larger than {0} MB.', (MAX_PICTURE // (1024 * 1024)))
    try:
        with open(path, "rb") as f:
            head = f.read(12)
    except OSError as err:
        return None, tr('The picture cannot be read: {0}', (err.strerror or err))
    kind = sniff(head)
    if kind is None:
        return None, Msg('The file contains no PNG, JPEG or WebP, although its name says otherwise.')
    return kind, ""


def _picture_version(path: str) -> str:
    try:
        stat = os.stat(path)
    except OSError:
        return "0"
    return f"{int(stat.st_mtime)}-{stat.st_size}"


def look(prefs: dict) -> dict:
    """The shell's part of /api/state (CONTRACT.md): {accent, motion, background, background_url, ui_scale}, plus
    compact, notify_shaders and background_choice (what the user picked). A picture that is gone or broken shows the
    glow, and background_choice still says "picture" so that the Settings page can say why."""
    choice = prefs["background"]
    background, url = choice, None
    if choice == "banner":
        background, url = "image", BANNER_URL
    elif choice == "picture":
        if picture_type(prefs["picture"]):
            background, url = "image", f"{PICTURE_URL}?v={_picture_version(prefs['picture'])}"
        else:
            background = "glow"
    return {"accent": prefs["accent"], "motion": prefs["motion"], "background": background, "background_url": url,
            "ui_scale": prefs["ui_scale"], "compact": prefs["compact"], "notify_shaders": prefs["notify_shaders"],
            "background_choice": choice,
            **{k: prefs.get(k, DEFAULTS[k]) for k in (*STYLE_CHOICES, *COLOUR_KEYS)}}


def _picture_info(prefs: dict) -> dict:
    path = prefs["picture"]
    if not path:
        return {"chosen": False, "name": "", "ok": False, "problem": "", "size": None, "type": None}
    kind, problem = picture_check(path)
    try:
        size = os.path.getsize(path)
    except OSError:
        size = None
    return {"chosen": True, "name": os.path.basename(path), "ok": kind is not None, "problem": problem,
            "size": size, "type": kind}


def prefs_answer(ctx, prefs: dict | None = None) -> dict:
    """What the Settings page shows of the look: the preferences, what the shell applies, the choices."""
    prefs = load(ctx) if prefs is None else prefs
    return {"prefs": {key: prefs[key] for key in DEFAULTS if key != "picture"},
            "look": look(prefs),
            "picture": _picture_info(prefs),
            "accents": [{"id": a, "name": ACCENT_NAMES[a]} for a in ACCENTS],
            "backgrounds": [{"id": b, "name": BACKGROUND_NAMES[b]} for b in BACKGROUNDS],
            "ui_scales": list(UI_SCALES),
            "languages": [{"id": code, "name": name} for code, name in common.LANGUAGES.items()],
            "can_pick": bool(ctx.can_run)}


def set_prefs(ctx, body: dict) -> dict:
    """Lays the valid keys of `body` over the preferences and saves them. ApiError (400) for a value that is not
    one of the choices: nothing is saved then."""
    changes: dict = {}
    if "accent" in body:
        changes["accent"] = common.arg_choice(body, "accent", ACCENTS)
        changes["custom_color"] = ""
    for key, choices in STYLE_CHOICES.items():
        if key in body:
            changes[key] = common.arg_choice(body, key, choices)
    for key in COLOUR_KEYS:
        if key in body:
            value = common.arg_str(body, key, max_len=7)
            if value and not re.fullmatch(r"#[0-9a-fA-F]{6}", value):
                raise ApiError("Введите цвет в формате #RRGGBB.")
            changes[key] = value.lower()
    if "motion" in body:
        value = body.get("motion")
        changes["motion"] = ("on" if value else "off") if isinstance(value, bool) \
            else common.arg_choice(body, "motion", ("on", "off"))
    if "background" in body:
        changes["background"] = common.arg_choice(body, "background", BACKGROUNDS)
    if "ui_scale" in body:
        scale = common.arg_float(body, "ui_scale", lo=0.8, hi=1.5)
        nearest = min(UI_SCALES, key=lambda s: abs(s - scale))
        if abs(nearest - scale) > 1e-6:
            raise ApiError(Msg('Interface scale: no such value. Possible: ')
                           + ", ".join(f"{round(s * 100)} %" for s in UI_SCALES) + ".")
        changes["ui_scale"] = nearest
    for key in ("compact", "notify_shaders"):
        if key in body:
            changes[key] = common.arg_bool(body, key)
    if "language" in body:
        changes["language"] = common.arg_choice(body, "language", tuple(common.LANGUAGES))
    if not changes:
        raise ApiError(Msg('Nothing to change: the request has no appearance settings.'))

    def change(data: dict) -> dict:
        prefs = normalise(data)
        if changes.get("background") == "picture" and not picture_type(prefs["picture"]):
            raise ApiError(Msg('Choose a picture first: the "Choose picture" button.'), status=409)
        prefs.update(changes)
        return normalise(prefs)

    with _lock:
        prefs = ctx.update_json(PREFS_FILE, {}, change)
    prefs = normalise(prefs)
    common.set_language(prefs["language"])
    ctx.changed("appearance")
    return prefs_answer(ctx, prefs)


def set_picture(ctx, path: str) -> dict:
    """Keeps `path` (a file the user chose in the system's dialog: never a path from the page) as the background
    picture and shows it. ApiError when it is not a PNG, JPEG or WebP under 40 MB."""
    path = os.path.abspath(path)
    kind, problem = picture_check(path)
    if kind is None:
        raise ApiError(tr('This picture does not fit: {0}', (problem)))

    def change(data: dict) -> dict:
        prefs = normalise(data)
        prefs["picture"], prefs["background"] = path, "picture"
        return prefs

    with _lock:
        prefs = ctx.update_json(PREFS_FILE, {}, change)
    prefs = normalise(prefs)
    common.set_language(prefs["language"])
    ctx.changed("appearance")
    return prefs_answer(ctx, prefs)


def forget_picture(ctx) -> dict:
    def change(data: dict) -> dict:
        prefs = normalise(data)
        prefs["picture"] = ""
        if prefs["background"] == "picture":
            prefs["background"] = DEFAULTS["background"]
        return prefs

    with _lock:
        prefs = ctx.update_json(PREFS_FILE, {}, change)
    prefs = normalise(prefs)
    common.set_language(prefs["language"])
    ctx.changed("appearance")
    return prefs_answer(ctx, prefs)


def reset_prefs(ctx) -> dict:
    with _lock:
        prefs = save(ctx, dict(DEFAULTS))
    ctx.changed("appearance")
    return prefs_answer(ctx, prefs)


# ---------------------------------------------------------------- the folders (the core's launcher.json)

def _writable(path: str) -> bool:
    return os.access(path, os.W_OK)


def game_dir_problem(core, path: str) -> str:
    """Why `path` is not a game folder ("" when it is): the folder must hold game_scarlett_master.exe."""
    if not path:
        return Msg('The game folder is not selected.')
    if not os.path.isdir(path):
        return Msg('There is no such folder.')
    if not core.game_exe_present(path):
        return tr('This folder has no {0}: choose the folder where it is.', (core.EXPECTED_EXE))
    return ""


def mods_dir_problem(path: str) -> str:
    """Why `path` cannot be chosen as the mods folder ("" when it can): it must be a folder. (A folder that is set
    and gone since is not a problem of the setting: folders() says exists: false.)"""
    if path and not os.path.isdir(path):
        return Msg('There is no such folder.')
    return ""


def _count_mods(folder: str, limit: int = 500) -> int | None:
    try:
        names = os.listdir(folder)
    except OSError:
        return None
    found = 0
    for name in names[:limit]:
        if os.path.isfile(os.path.join(folder, name, "mod.json")):
            found += 1
    return found


def _disk(path: str) -> dict | None:
    usage = common.disk_usage(path) if path else None
    if usage is None:
        return None
    drive = os.path.splitdrive(usage["path"])[0] or usage["path"]
    return {"drive": drive, "free_mb": usage["free_mb"], "total_mb": usage["total_mb"]}


def folders(ctx) -> dict:
    """The three folders: what is set, what is in use, whether it can be used, the drive's free room. Cheap: no
    folder is made or written to (a GET must not change the PC)."""
    core = ctx.core
    settings = ctx.settings()
    game = settings.get("game_dir", "").strip()
    data_set = settings.get("data_dir", "").strip()
    data = ctx.data_root()
    mods_set = settings.get("mods_dir", "").strip()
    mods = ctx.mods_dir()
    if os.path.isdir(data):
        data_problem = "" if _writable(data) else Msg('This folder cannot be written to: choose another.')
    else:
        data_problem = ""
    return {
        "game_dir": {"value": game, "set": bool(game), "ok": not game_dir_problem(core, game),
                     "problem": game_dir_problem(core, game) if game else "", "exe": core.EXPECTED_EXE,
                     "disk": _disk(game)},
        "data_dir": {"value": data_set, "in_use": data, "default": not data_set, "exists": os.path.isdir(data),
                     "ok": not data_problem, "problem": data_problem, "disk": _disk(data)},
        "mods_dir": {"value": mods_set, "in_use": mods, "default": not mods_set, "exists": os.path.isdir(mods),
                     "mods": _count_mods(mods) if os.path.isdir(mods) else None,
                     "ok": True, "problem": "", "disk": _disk(mods)},
        "settings_dir": ctx.settings_dir,
        "shared_with": "launcher.json",
        "can_pick": bool(ctx.can_run),
        "game_running": bool(ctx.game_running()),
    }


def set_folder(ctx, what: str, path: str) -> dict:
    """Keeps `path` (from the system's dialog, or "" for the default) as the folder `what` in the core's
    launcher.json, after the folder's check. ApiError with the reason otherwise; nothing is saved then."""
    if what not in FOLDERS:
        raise ApiError(Msg('There is no such folder in the settings.'))
    path = os.path.normpath(os.path.abspath(path)) if path else ""
    if what == "game_dir":
        if not path:
            raise ApiError(Msg('The game folder cannot be left empty: choose it.'))
        problem = game_dir_problem(ctx.core, path)
    elif what == "data_dir":
        ctx.require_no_game(Msg('change the data folder'))
        problem = ctx.core.data_dir_problem(path) if path else ""
    else:
        problem = mods_dir_problem(path)
    if problem:
        raise ApiError(problem)
    ctx.update_settings(**{what: path})
    ctx.changed()   # the folders matter to every page (the game folder to Play, the data folder to Saves, ...)
    return folders(ctx)


def _pick_folder(ctx, body: dict) -> dict:
    what = common.arg_choice(body, "what", FOLDERS)
    current = folders(ctx)[what]
    initial = current.get("in_use") or current.get("value") or ""
    if what == "game_dir" and not initial:
        initial = os.path.expanduser("~")
    chosen = ctx.pick_folder(FOLDER_TITLES[what], initial)
    if not chosen:
        return {"chosen": False, **folders(ctx)}
    return {"chosen": True, **set_folder(ctx, what, chosen)}


def default_folder(ctx, what: str) -> str:
    """The folder a reset gives back. The data folder: the one a new install gets, %LOCALAPPDATA%\\CognacData
    (install.default_data_dir); in a launcher with a settings folder of its own (tests, a preview) its own
    `<settings>\\data`, so that nothing of the user's is taken up there. "" (the core's own default) for the mods
    folder, and for the data folder when the install module did not load."""
    if what != "data_dir":
        return ""
    if ctx.isolated:
        return os.path.join(ctx.settings_dir, "data")
    install = ctx.module("install")
    named = getattr(install, "default_data_dir", None)
    return named() if callable(named) else ""


def _reset_folder(ctx, body: dict) -> dict:
    what = common.arg_choice(body, "what", ("data_dir", "mods_dir"))
    return set_folder(ctx, what, default_folder(ctx, what))


def _open_folder(ctx, body: dict) -> dict:
    what = common.arg_choice(body, "what", FOLDERS + ("settings",))
    if what == "settings":
        path = ctx.settings_dir
    else:
        info = folders(ctx)[what]
        path = info.get("in_use") or info.get("value")
        if not path:
            raise ApiError(Msg('The game folder has not been chosen yet.'))
        if what == "game_dir" and not os.path.isdir(path):
            raise ApiError(Msg('There is no such folder.'), status=404)
    return ctx.open_folder(path)


def _confirmed_reset(ctx, body: dict) -> dict:
    """The look back to the defaults, only when the page says it asked first (confirm: true)."""
    if body.get("confirm") is not True:
        raise ApiError(Msg('The appearance reset was not confirmed.'), status=400)
    return reset_prefs(ctx)


def _pick_picture(ctx, _body: dict) -> dict:
    prefs = load(ctx)
    initial = os.path.dirname(prefs["picture"]) if prefs["picture"] else os.path.expanduser("~")
    chosen = ctx.pick_file(Msg('Background picture'), initial, PICTURE_KINDS)
    if not chosen:
        return {"chosen": False, **prefs_answer(ctx, prefs)}
    return {"chosen": True, **set_picture(ctx, chosen)}


def _background_media(ctx, _query: dict):
    prefs = load(ctx)
    kind = picture_type(prefs["picture"]) if prefs["picture"] else None
    if kind is None:
        raise ApiError(Msg('There is no background picture.'), status=404)
    return common.File(prefs["picture"], kind)


# ---------------------------------------------------------------- about

def _git(ctx, *args: str) -> str:
    code, out = common.quiet_run(["git", "-C", ctx.repo, *args], timeout=5.0)
    return out.strip() if code == 0 else ""


def _repo_facts(ctx) -> dict:
    """The commit and its date, asked of git once a run (cached). The origin's address is not shown: it may name a
    private repository, and the About page is the one people take screenshots of."""
    with _lock:
        cached = _facts_cache.get(ctx.repo)
        if cached is None:
            commit = _git(ctx, "rev-parse", "--short", "HEAD")
            cached = {"commit": commit if re.fullmatch(r"[0-9a-f]{4,40}", commit) else None,
                      "commit_date": _git(ctx, "log", "-1", "--format=%cs") or None}
            _facts_cache[ctx.repo] = cached
        return dict(cached)


def _rel(*parts: str) -> str:
    return "\\".join(parts) if common.WINDOWS else "/".join(parts)


def runtime_builds(repo: str) -> list[dict]:
    """The runtime's builds in d3d12\\target (play, diag): whether leonida.exe is there, when it was built, how big
    it is and the features of built-with.txt. Paths are relative to the checkout."""
    builds = []
    for name in BUILDS:
        folder = os.path.join(repo, "d3d12", "target", name)
        exe = os.path.join(folder, "leonida.exe")
        try:
            stat = os.stat(exe)
            present, built, size = True, stat.st_mtime, stat.st_size
        except OSError:
            present, built, size = False, None, None
        features: list[str] = []
        try:
            with open(os.path.join(folder, "built-with.txt"), encoding="utf-8", errors="replace") as f:
                features = [part.strip() for part in f.read().replace("\n", ",").split(",") if part.strip()]
        except OSError:
            pass
        builds.append({"name": name, "present": present, "built": built, "size": size, "features": features,
                       "exe": _rel("d3d12", "target", name, "leonida.exe")})
    return builds


def package_manifest(repo: str) -> str | None:
    """The Xbox package the repository's manifest describes: game/xbox-<version>.json -> "<version>"."""
    names = sorted(glob.glob(os.path.join(repo, "game", "xbox-*.json")))
    return os.path.basename(names[-1])[len("xbox-"):-len(".json")] if names else None


_LINK = re.compile(r"\[([^\]]+)\]\(([^)\s]+)\)")


def _plain(text: str) -> tuple[str, list[dict]]:
    """Markdown of a credit line as plain text and its links ([{text, url}], http(s) only)."""
    links = [{"text": label, "url": url} for label, url in _LINK.findall(text) if re.match(r"https?://", url)]
    plain = _LINK.sub(lambda m: m.group(1), text)
    plain = plain.replace("**", "").replace("`", "")
    return re.sub(r"\s+", " ", plain).strip(), links


def readme_credits(repo: str, readme: tuple = ("d3d12", "README.md")) -> list[dict]:
    """The bullets of "## Credits" in a README of the checkout (d3d12/README.md unless `readme` names another), read
    now: [{text, links, source}]. [] when it cannot be read."""
    source = "/".join(readme)
    try:
        with open(os.path.join(repo, *readme), encoding="utf-8") as f:
            lines = f.read().splitlines()
    except OSError:
        return []
    items: list[str] = []
    inside = False
    for line in lines:
        if line.startswith("## "):
            if inside:
                break
            inside = line.strip().lower() == "## credits"
            continue
        if not inside:
            continue
        if line.startswith("- "):
            items.append(line[2:])
        elif items and line.startswith("  ") and line.strip():
            items[-1] += " " + line.strip()
        elif items and not line.strip():
            items.append("")     # a blank line ends a bullet
    credits = []
    for item in items:
        if item.strip():
            text, links = _plain(item)
            credits.append({"text": text, "links": links, "source": source})
    return credits


# The two the d3d12 README's Credits do not name as bullets of their own: the project this one continues (README.md's
# Credits) and the runtime's direct origin (d3d12/README.md's opening paragraph). Read at run time; these are the
# words used when a README cannot be read.
LEONIDA_FALLBACK = ("Leonida by NotRexed and contributors: the original project, which this repository continues "
                    "(README.md).")
ORIGIN_NAME = "trustno1-coder/VIctory-NVIDIA"
ORIGIN_FALLBACK = ("trustno1-coder/VIctory-NVIDIA: the NVIDIA fork of VIctory the Direct3D 12 runtime came through "
                   "(d3d12/README.md).")


def leonida_credit(repo: str) -> dict:
    """The credit of the original Leonida project and its author: the bullet of README.md's Credits that names
    NotRexed, read now; the fallback words otherwise."""
    for item in readme_credits(repo, ("README.md",)):
        if "notrexed" in item["text"].casefold():
            return item
    return {"text": LEONIDA_FALLBACK, "links": [], "source": "README.md"}


def origin_credit(repo: str) -> dict:
    """The credit of the runtime's direct origin: the sentence of d3d12/README.md's opening paragraph (before its
    first "## ") that names trustno1-coder/VIctory-NVIDIA, read now; the fallback words otherwise."""
    try:
        with open(os.path.join(repo, "d3d12", "README.md"), encoding="utf-8") as f:
            head = f.read(16384).split("\n## ", 1)[0]
    except OSError:
        head = ""
    # Its address, as README.md's Credits link it.
    links = [link for item in readme_credits(repo, ("README.md",)) for link in item["links"]
             if ORIGIN_NAME.casefold() in link["url"].casefold()][:1]
    for paragraph in re.split(r"\n\s*\n", head):
        flat = re.sub(r"\s+", " ", paragraph).strip()
        if ORIGIN_NAME.casefold() not in flat.casefold():
            continue
        for sentence in re.split(r"(?<=\.)\s+(?=[A-Z])", flat):
            if ORIGIN_NAME.casefold() in sentence.casefold():
                text, own = _plain(sentence)
                # ("It grew from ..." stands alone in a list of credits: it is the runtime that grew.)
                text = re.sub(r"^It\b", "The Direct3D 12 runtime", text)
                return {"text": text, "links": own or links, "source": "d3d12/README.md"}
    return {"text": ORIGIN_FALLBACK, "links": links, "source": "d3d12/README.md"}


def core_credits(core) -> list[str]:
    """The credit lines of the core's ABOUT (tools/leonida_launcher.py), joined where they wrap."""
    about = getattr(core, "ABOUT", "") or ""
    lines: list[str] = []
    for line in about.splitlines():
        if line.startswith("  - "):
            lines.append(line[4:].strip())
        elif lines and line.startswith("    ") and line.strip():
            lines[-1] += " " + line.strip()
    return lines


def credits(ctx) -> list[dict]:
    """The original Leonida project and its author (README.md), the runtime's direct origin when the d3d12 README's
    Credits do not name it (its opening paragraph), the d3d12 README's Credits, then the lines of the core's ABOUT
    whose subject those do not name (NVIDIA's DLSS and Streamline, which the user fetches)."""
    runtime = readme_credits(ctx.repo)
    found = [leonida_credit(ctx.repo)]
    if not any(ORIGIN_NAME.casefold() in item["text"].casefold() for item in runtime):
        found.append(origin_credit(ctx.repo))
    found += runtime
    known = " ".join(item["text"] for item in found).lower()
    for line in core_credits(ctx.core):
        first = re.sub(r"('s|[,.:;])+$", "", line.split()[0]) if line.split() else ""
        # The subject as a name of its own: "NVIDIA" is not named by "trustno1-coder/VIctory-NVIDIA".
        named = first and re.search(rf"(?<![\w/-]){re.escape(first.lower())}(?![\w/-])", known)
        if first and not named:
            text, links = _plain(line)
            found.append({"text": text, "links": links, "source": "tools/leonida_launcher.py"})
    return found


def about(ctx) -> dict:
    """What the About page shows. No absolute path: everything of the checkout is named relative to it."""
    repo = _repo_facts(ctx)
    builds = runtime_builds(ctx.repo)
    licence_present = os.path.isfile(_licence_path(ctx))
    guide = "cognac_launcher.md"
    if os.path.isfile(os.path.join(getattr(ctx, "app_root", None) or ctx.repo, "docs", "cognac_launcher.txt")):
        guide = "cognac_launcher.txt"
    return {
        "launcher": {"name": common.APP_NAME, "version": VERSION,
                     "python": ".".join(str(part) for part in sys.version_info[:3]),
                     "platform": f"{platform.system()} {platform.release()}".strip(),
                     "settings_files": [_rel("%APPDATA%", "Leonida", "cognac", "*.json"),
                                        _rel("%APPDATA%", "Leonida", "launcher.json")]},
        "core": {"name": "Leonida Continued (D3D12)", "commit": repo["commit"], "commit_date": repo["commit_date"],
                 "builds": builds,
                 "dlss_files": os.path.isfile(os.path.join(ctx.repo, DLSS_DLL)), "dlss_path": DLSS_DLL,
                 "package": package_manifest(ctx.repo)},
        "unofficial": UNOFFICIAL,
        "what_it_is": list(WHAT_IT_IS),
        "credits": credits(ctx),
        "licence": {"id": LICENCE_ID, "notice": LICENCE_NOTICE, "file": "LICENSE", "present": licence_present},
        "docs": [_rel("docs", guide), "README.md"],
    }


def _licence_path(ctx) -> str:
    """The launcher's LICENSE (beside it), else the active runtime checkout's."""
    own = os.path.join(getattr(ctx, "app_root", None) or ctx.repo, "LICENSE")
    return own if os.path.isfile(own) else os.path.join(ctx.repo, "LICENSE")


def licence_text(ctx) -> dict:
    """The repository's LICENSE as text, for the dialog on the About page."""
    path = _licence_path(ctx)
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            text = f.read(256 * 1024)
    except OSError:
        raise ApiError(Msg('There is no LICENSE file in the repository root.'), status=404) from None
    return {"id": LICENCE_ID, "file": "LICENSE", "text": text}


# ---------------------------------------------------------------- the end of a long shader compile

COMPILE_STAGES = ("shaders", "pipelines")
AFTER_COMPILE = ("start", "run")
NOTIFY_AFTER_S = 30.0       # a compile shorter than this (the caches were warm) is not worth a message


class CompileWatch:
    """Tells from the runner's "run" snapshots (runner.RunState.snapshot: started_at, kind, busy, stage, fine) when
    a shader compile that took at least NOTIFY_AFTER_S seconds has ended: a game start that moved on to its window,
    or a "prepare only" run that ended well. Pure: feed() is given each snapshot and the time."""

    def __init__(self, after_s: float | None = None):
        self.after_s = NOTIFY_AFTER_S if after_s is None else after_s
        self.run_id: object = None
        self.compile_from: float | None = None
        self.told = False

    def feed(self, run: object, now: float) -> dict | None:
        """The notice to give ({title, text, seconds}) or None."""
        if not isinstance(run, dict):
            return None
        run_id = run.get("started_at")
        if run_id != self.run_id:
            self.run_id, self.compile_from, self.told = run_id, None, False
        stage = run.get("stage")
        busy = bool(run.get("busy"))
        if busy and stage in COMPILE_STAGES:
            if self.compile_from is None:
                self.compile_from = now
            return None
        if self.told or self.compile_from is None:
            return None
        seconds = now - self.compile_from
        if seconds < self.after_s:
            if not busy or stage in AFTER_COMPILE:
                self.compile_from = None
            return None
        if run.get("kind") == "prepare":
            if busy or not run.get("fine"):
                return None
            self.told = True
            return {"title": Msg('Shaders prepared'), "seconds": round(seconds),
                    "text": tr('The shader build finished in {0}. You can play.', (_duration(seconds)))}
        if busy and stage in AFTER_COMPILE:
            self.told = True
            return {"title": Msg('Shaders built'), "seconds": round(seconds),
                    "text": tr('The shader build took {0}: the game is starting.', (_duration(seconds)))}
        if not busy:
            self.compile_from = None     # the start ended in its compile: the runner says how
        return None


def _duration(seconds: float) -> str:
    minutes, rest = divmod(int(round(seconds)), 60)
    return tr('{0} min {1:02d} s', (minutes), (rest)) if minutes else tr('{0} s', (rest))


_watch_stop = threading.Event()
_watch_thread: threading.Thread | None = None


def _watch(ctx, stop: threading.Event) -> None:
    watch = CompileWatch()
    while not stop.wait(1.0):
        try:
            notice = watch.feed(ctx.bus.last("run"), time.monotonic())
            if notice and load(ctx)["notify_shaders"]:
                ctx.toast(f"{notice['title']}. {notice['text']}", "ok")
                ctx.bus.publish("appearance-notify", notice)
        except Exception:   # the watcher must outlive a bad snapshot
            traceback.print_exc()


def windows_language() -> str | None:
    """The language Windows is shown in to this user, when the interface has it ("ru", "en"); None otherwise."""
    try:
        code = ctypes.WinDLL("kernel32").GetUserDefaultUILanguage()
    except (AttributeError, OSError):       # not Windows
        return None
    return {0x19: "ru", 0x09: "en"}.get(code & 0x3FF)


def start(ctx) -> None:
    global _watch_thread
    # The interface's language as last chosen; until a choice is saved COGNAC_LANG's, else the one Windows is shown
    # in (the Cognac pages are Russian: on a Russian PC the rest is too, from the first start), else English. A
    # settings folder of its own (tests, the preview) starts in English on every PC.
    saved = ctx.read_json(PREFS_FILE, {})
    if isinstance(saved, dict) and saved.get("language") in common.LANGUAGES:
        common.set_language(saved["language"])
    elif not ctx.isolated and not os.environ.get("COGNAC_LANG"):
        first = windows_language()
        if first in common.LANGUAGES:
            DEFAULTS["language"] = first        # what the settings show, and what is saved with any other choice
            common.set_language(first)
    _watch_stop.clear()
    _watch_thread = threading.Thread(target=_watch, args=(ctx, _watch_stop), name="cognac-appearance-watch",
                                     daemon=True)
    _watch_thread.start()


def stop(ctx) -> None:
    _watch_stop.set()
    thread = _watch_thread
    if thread is not None and thread.is_alive() and thread is not threading.current_thread():
        thread.join(timeout=2.0)


# ---------------------------------------------------------------- the module's shape

def edition_id(ultimate, vice):
    return ("ultimate" if ultimate else "standard") + ("-vice" if vice else "")


def store_options(ctx):
    rt = ctx.module("runtimes") if hasattr(ctx, "module") else None
    info = rt.cognac_info(ctx) if hasattr(rt, "cognac_info") else {}
    enabled = "city-store" in info.get("features", [])
    requests = ctx.read_json("city-store", {})
    requests = requests if isinstance(requests, dict) else {}
    identity = False
    if enabled and os.name == "nt":
        try:
            length = ctypes.c_uint32(0)
            query = ctypes.windll.kernel32.GetCurrentPackageFullName
            identity = query(ctypes.byref(length), None) == 122 and 0 < length.value < 512
        except (AttributeError, OSError):
            pass
    return dict(available=enabled, root=info.get("root", ""), identity=bool(identity),
                ultimateEdition=requests.get("ultimateEdition") is True,
                viceCityPack=requests.get("viceCityPack") is True)


def edition_data(ctx):
    raw = ctx.read_json("edition-profiles", {})
    raw = raw if isinstance(raw, dict) else {}
    paths = raw.get("folders")
    allowed = {edition_id(a, b) for a in (False, True) for b in (False, True)}
    folders = {k: p for k, p in paths.items() if k in allowed and isinstance(p, str) and os.path.isabs(p)
               and not p.startswith("\\\\") and len(p) < 1024 and "\x00" not in p} if isinstance(paths, dict) else {}
    current = ctx.game_dir()
    if "standard" not in folders and current and not raw:
        folders["standard"] = current
    return dict(ultimateEdition=raw.get("ultimateEdition") is True, viceCityPack=raw.get("viceCityPack") is True,
                folders=folders, current=current, store=store_options(ctx))


def editions(ctx, body=None):
    """The labels address local installation folders. Never change game contents or ownership."""
    with _lock:
        prefs = edition_data(ctx)
        if body is None:
            return prefs
        if not ctx.can_run or ctx.isolated:
            raise ApiError("Профили установок недоступны в режиме просмотра.", status=409)
        ctx.require_no_game("сменить профиль установки")
        ultimate = common.arg_bool(body, "ultimateEdition")
        vice = common.arg_bool(body, "viceCityPack")
        action = common.arg_choice(body, "action", ("select", "pick", "current", "unbind", "store"))
        if action == "store":
            store = prefs["store"]
            if not store["available"] or store["root"] != body.get("root"):
                raise ApiError("Выберите City с поддержкой Microsoft Store и повторите проверку.", status=409)
            ctx.write_json("city-store", dict(ultimateEdition=ultimate, viceCityPack=vice))
            ctx.changed()
            return edition_data(ctx)
        paths = prefs["folders"]
        key = edition_id(ultimate, vice)
        current = prefs["current"]
        path = paths.get(key)
        if action == "pick":
            path = ctx.pick_folder("Папка установленной игры для профиля", path or current or os.path.expanduser("~"))
            if not path:
                return dict(prefs, cancelled=True)
        elif action == "current":
            if not current: raise ApiError("Папка игры пока не выбрана.")
            path = current
        elif action == "unbind":
            paths.pop(key, None)
            path = None
        # An unassigned label is just a preference. Choosing it never changes the current launch path.
        if path:
            if path.startswith("\\\\"):
                raise ApiError("Выберите локальную папку игры.")
            path = os.path.abspath(path)
            problem = game_dir_problem(ctx.core, path)
            if problem:
                raise ApiError(problem)
            paths[key] = path
        ctx.require_no_game("сменить профиль установки")
        if ctx.game_dir() != current:
            raise ApiError("Папка игры изменилась. Откройте список заново.", status=409)
        changed = path and os.path.normcase(path) != os.path.normcase(current)
        if changed:
            ctx.update_settings(game_dir=path)
        try:
            ctx.write_json("edition-profiles", dict(ultimateEdition=ultimate, viceCityPack=vice, folders=paths))
        except OSError:
            if changed:
                ctx.update_settings(game_dir=current)
            raise
        ctx.changed()
        return edition_data(ctx)



def routes(ctx) -> dict:
    """(METHOD, "/api/appearance/<action>") -> handler(body: dict) -> dict. GET handlers get the query as the dict."""
    return {
        ("GET", "/api/appearance/editions"): lambda query: editions(ctx),
        ("POST", "/api/appearance/editions"): lambda body: editions(ctx, body),
        ("GET", "/api/appearance/prefs"): lambda _query: prefs_answer(ctx),
        ("POST", "/api/appearance/set"): lambda body: set_prefs(ctx, body),
        ("POST", "/api/appearance/reset"): lambda body: _confirmed_reset(ctx, body),
        ("POST", "/api/appearance/pick-picture"): lambda body: _pick_picture(ctx, body),
        ("POST", "/api/appearance/forget-picture"): lambda _body: forget_picture(ctx),
        ("GET", "/media/appearance/background"): lambda query: _background_media(ctx, query),
        ("GET", "/api/appearance/folders"): lambda _query: folders(ctx),
        ("POST", "/api/appearance/pick-folder"): lambda body: _pick_folder(ctx, body),
        ("POST", "/api/appearance/reset-folder"): lambda body: _reset_folder(ctx, body),
        ("POST", "/api/appearance/open-folder"): lambda body: _open_folder(ctx, body),
        ("GET", "/api/appearance/about"): lambda _query: about(ctx),
        ("GET", "/api/appearance/licence"): lambda _query: licence_text(ctx),
    }


def state(ctx) -> dict:
    """This module's part of GET /api/state (under "appearance"): what the shell applies at boot. Cheap: one small
    JSON file and, with a picture chosen, its size and first 12 bytes."""
    return look(load(ctx))
