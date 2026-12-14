"""Cognac Launcher backend: mouse, keyboard and gamepad settings, key remapping (owner: CONTROLS).

What reaches the game is the runtime's own LEONIDA_* variables of its keyboard-and-mouse pad and its gamepads
(d3d12/crates/leonida-hle/src/modules/gameinput.rs, gameinput/kbm.rs, gameinput/family.rs, glyphs.rs), handed to
the start script through -MoreText by config.play_command: `more_text(ctx)` gives the "NAME=value" words of those
that differ from the runtime's defaults, and nothing else (`env(ctx)` the same as a dict).

Key remapping is LEONIDA_KBM_REMAP (kbm.rs `Remap`; docs/gameinput.md "Other keys for the same actions"): a list of
`<key>:<as>` pairs. Pressing <key> counts as pressing the built-in layout's key <as>; a key named on the left is no
longer itself; `<key>:None` makes a key do nothing; two keys may stand for one; the last pair on a key wins. It is a
table of KEYS, not of actions (W walks on foot and accelerates in a vehicle, and the key that takes its place takes
both meanings), so it is kept here as such: a `mapping` {pressed key: the layout key it stands for, or None}, every
key not in it standing for itself. Rebinding the action of layout key D to the key N (`rebind`): N stands for D; the
key D was on (O) is given what N stood for when that was an action of the tables (a swap), else it is made nothing
when it is a key of the tables (D:None), or left to itself when it is not. That gives exactly the pairs the brief
names: "N:D" for each moved action and "D:None" unless another action's key is now D.

The tables (which layout key does what, on foot and in a vehicle) are kbm.rs's SHARED, FOOT_ONLY and VEHICLE_ONLY,
and gameinput.rs's FALLBACK_BUTTONS with fallback()'s axes for LEONIDA_KBM=classic; tests/test_cognac_controls.py
reads kbm.rs and checks that the copies below are still the code's. The meaning of each pad input on foot and in a
vehicle is docs/gameinput.md's pad table.

Routes (all JSON; POSTs answer the whole state of GET /api/controls/state plus "result"):
    GET  /api/controls/schema     key names, browser codes, the tables, the options and their ranges
    GET  /api/controls/state      the options, the remap and what it means, the LEONIDA_ words, whether the start
                                  command carries them
    POST /api/controls/option     {name, value} or {values: {name: value}}
    POST /api/controls/bind       {action, context: "foot"|"vehicle", key, replace?, also?, dry_run?}
    POST /api/controls/unbind     {action, key?, dry_run?}
    POST /api/controls/reset      {what: "action"|"option"|"keys"|"keyboard"|"mouse"|"prompts"|"gamepad"|"all",
                                   action?, name?, dry_run?, confirm?} ("keys", "keyboard" and "all" need
                                   confirm: true unless dry_run: they wipe the whole key table)
    POST /api/controls/remap      {pairs: [{from, to}]} or {text: "X:Space,Space:None"}, dry_run?
    GET  /api/controls/devices    XInput slots 0-3: connected or not (xinput1_4.dll XInputGetState), nothing more
    GET  /api/controls/glyphs     whether the prompt glyph movies the runtime looks for are built
"""
from __future__ import annotations

import ctypes
import importlib.util
import os
import re
import sys
import threading
import time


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

FILE = "controls"           # <settings folder>\controls.json
VERSION = 1
REMAP_SINCE = "2026-12-01"  # the first runtime builds that read LEONIDA_KBM_REMAP
MAX_PAIRS = 128

# ---------------------------------------------------------------- key names (kbm.rs KEY_NAMES and key_named)

LETTERS = tuple(chr(c) for c in range(ord("A"), ord("Z") + 1))
DIGITS = tuple(str(n) for n in range(10))
FKEYS = tuple(f"F{n}" for n in range(1, 13))
NUMPAD = tuple(f"Num{n}" for n in range(10))
# kbm.rs KEY_NAMES, in its order.
NAMED = ("Space", "Enter", "Esc", "Tab", "Back", "LShift", "RShift", "LCtrl", "RCtrl", "LAlt", "RAlt", "Caps", "Up",
         "Down", "Left", "Right", "Insert", "Delete", "Home", "End", "PageUp", "PageDown", "Mouse1", "Mouse2",
         "Mouse3", "Mouse4", "Mouse5", "Comma", "Period", "Slash", "Semicolon", "Quote", "LBracket", "RBracket",
         "Backslash", "Minus", "Equals", "Grave")
KEY_NAMES = LETTERS + DIGITS + FKEYS + NUMPAD + NAMED
NONE = "None"
_CANONICAL = {name.lower(): name for name in KEY_NAMES}
_ORDER = {name: index for index, name in enumerate(KEY_NAMES)}

# Full name and the text on a key cap. Letters and digits are themselves.
_LABELS = {
    "Space": (Msg('Space'), Msg('Space')), "Enter": ("Enter", "Enter"), "Esc": ("Esc", "Esc"), "Tab": ("Tab", "Tab"),
    "Back": ("Backspace", "Backspace"), "LShift": (Msg('Left Shift'), Msg('L Shift')), "RShift": (Msg('Right Shift'), Msg('R Shift')),
    "LCtrl": (Msg('Left Ctrl'), Msg('L Ctrl')), "RCtrl": (Msg('Right Ctrl'), Msg('R Ctrl')), "LAlt": (Msg('Left Alt'), Msg('L Alt')),
    "RAlt": (Msg('Right Alt'), Msg('R Alt')), "Caps": ("Caps Lock", "Caps Lock"), "Up": (Msg('Up arrow'), "↑"),
    "Down": (Msg('Down arrow'), "↓"), "Left": (Msg('Left arrow'), "←"), "Right": (Msg('Right arrow'), "→"),
    "Insert": ("Insert", "Ins"), "Delete": ("Delete", "Del"), "Home": ("Home", "Home"), "End": ("End", "End"),
    "PageUp": ("Page Up", "PgUp"), "PageDown": ("Page Down", "PgDn"),
    "Mouse1": (Msg('Left mouse button'), Msg('LMB')), "Mouse2": (Msg('Right mouse button'), Msg('RMB')),
    "Mouse3": (Msg('Middle mouse button (wheel)'), Msg('MMB')), "Mouse4": (Msg('Side mouse button "back"'), Msg('Mouse 4')),
    "Mouse5": (Msg('Side mouse button "forward"'), Msg('Mouse 5')),
    "Comma": (Msg('Comma'), ","), "Period": (Msg('Period'), "."), "Slash": (Msg('Slash'), "/"),
    "Semicolon": (Msg('Semicolon'), ";"), "Quote": (Msg('Apostrophe'), "'"), "LBracket": (Msg('Left bracket'), "["),
    "RBracket": (Msg('Right bracket'), "]"), "Backslash": (Msg('Backslash'), "\\"), "Minus": (Msg('Minus'), "-"),
    "Equals": (Msg('Equals'), "="), "Grave": (Msg('Grave accent'), "`"),
}
# The letter on the same key of the Russian (ЙЦУКЕН) layout: Windows gives these keys the virtual key of the Latin
# letter or sign, so W is the key with Ц on it.
_CYRILLIC = dict(zip("QWERTYUIOPASDFGHJKLZXCVBNM", "ЙЦУКЕНГШЩЗФЫВАПРОЛДЯЧСМИТЬ"))
_CYRILLIC.update({"LBracket": "Х", "RBracket": "Ъ", "Semicolon": "Ж", "Quote": "Э", "Comma": "Б", "Period": "Ю",
                  "Grave": "Ё", "Slash": "."})

GROUPS = (
    ("letters", Msg('Letters'), LETTERS),
    ("digits", Msg('Digits'), DIGITS),
    ("modifiers", Msg('Space, Enter, Shift, Ctrl, Alt'), ("Space", "Enter", "Esc", "Tab", "Back", "Caps", "LShift",
                                                     "RShift", "LCtrl", "RCtrl", "LAlt", "RAlt")),
    ("navigation", Msg('Arrows and navigation'), ("Up", "Down", "Left", "Right", "Insert", "Delete", "Home", "End",
                                           "PageUp", "PageDown")),
    ("mouse", Msg('Mouse'), ("Mouse1", "Mouse2", "Mouse3", "Mouse4", "Mouse5")),
    ("numpad", Msg('Numpad'), NUMPAD),
    ("function", "F1–F12", FKEYS),
    ("signs", Msg('Symbols'), ("Comma", "Period", "Slash", "Semicolon", "Quote", "LBracket", "RBracket", "Backslash",
                        "Minus", "Equals", "Grave")),
)

# KeyboardEvent.code -> the name. Letters follow the active layout in the page (event.key when it is a Latin
# letter), as Windows' virtual keys do; the rest are positions, which on the US and Russian layouts are the same
# virtual keys.
BROWSER_CODES = {f"Key{c}": c for c in LETTERS}
BROWSER_CODES.update({f"Digit{d}": d for d in DIGITS})
BROWSER_CODES.update({f"F{n}": f"F{n}" for n in range(1, 13)})
BROWSER_CODES.update({f"Numpad{n}": f"Num{n}" for n in range(10)})
BROWSER_CODES.update({
    "Space": "Space", "Enter": "Enter", "NumpadEnter": "Enter", "Escape": "Esc", "Tab": "Tab", "Backspace": "Back",
    "ShiftLeft": "LShift", "ShiftRight": "RShift", "ControlLeft": "LCtrl", "ControlRight": "RCtrl",
    "AltLeft": "LAlt", "AltRight": "RAlt", "CapsLock": "Caps", "ArrowUp": "Up", "ArrowDown": "Down",
    "ArrowLeft": "Left", "ArrowRight": "Right", "Insert": "Insert", "Delete": "Delete", "Home": "Home", "End": "End",
    "PageUp": "PageUp", "PageDown": "PageDown", "Comma": "Comma", "Period": "Period", "Slash": "Slash",
    "Semicolon": "Semicolon", "Quote": "Quote", "BracketLeft": "LBracket", "BracketRight": "RBracket",
    "Backslash": "Backslash", "Minus": "Minus", "Equal": "Equals", "Backquote": "Grave",
})
# With Num Lock off Windows reports the number pad's keys as these (Num5 as VK_CLEAR, which has no name).
NUMLOCK_OFF = {"Numpad0": "Insert", "Numpad1": "End", "Numpad2": "Down", "Numpad3": "PageDown", "Numpad4": "Left",
               "Numpad5": None, "Numpad6": "Right", "Numpad7": "Home", "Numpad8": "Up", "Numpad9": "PageUp"}
# MouseEvent.button -> the name (0 left, 1 middle, 2 right, 3 back, 4 forward).
MOUSE_BUTTONS = {"0": "Mouse1", "1": "Mouse3", "2": "Mouse2", "3": "Mouse4", "4": "Mouse5"}

# Keys the runtime reads itself, whatever they stand for (GetAsyncKeyState on the key as pressed).
RESERVED = {
    "F1": Msg('opens and closes the runtime settings menu'),
    "F3": Msg('shows and hides the numbers panel (when it is on)'),
    "F4": Msg('opens the trainer menu'),
    "F9": Msg('takes a debug frame capture (when a captures folder is set)'),
}
ALT_HELD_BACK = ("Tab", "Enter", "Space", "Esc")   # kbm.rs WITH_ALT


def key_name(text) -> str | None:
    """The canonical name of a key ("lshift" -> "LShift"), or None when it is not one of kbm.rs's names."""
    if not isinstance(text, str):
        return None
    return _CANONICAL.get(text.strip().lower())


def label(key: str | None) -> str:
    if key is None:
        return Msg('nothing')
    return _LABELS.get(key, (key, key))[0]


# ---------------------------------------------------------------- the tables (kbm.rs, gameinput.rs)

# Pad inputs: id -> (as shown, what the title does with it on foot, in a vehicle, category on foot, in a vehicle).
# The meanings are docs/gameinput.md's pad table; "not known" where it says so.
PAD = {
    "ls_up": (Msg('Left stick ↑'), Msg('Walk forward'), Msg('Lean forward on a motorcycle, nose down in the air'), "move", "drive"),
    "ls_down": (Msg('Left stick ↓'), Msg('Walk back'), Msg('Lean back, nose up'), "move", "drive"),
    "ls_left": (Msg('Left stick ←'), Msg('Walk left'), Msg('Steer left (in the air — roll)'), "move", "drive"),
    "ls_right": (Msg('Left stick →'), Msg('Walk right'), Msg('Steer right (in the air — roll)'), "move", "drive"),
    "rs_up": (Msg('Right stick ↑'), Msg('Camera up'), Msg('Camera up'), "camera", "camera"),
    "rs_down": (Msg('Right stick ↓'), Msg('Camera down'), Msg('Camera down'), "camera", "camera"),
    "rs_left": (Msg('Right stick ←'), Msg('Camera left'), Msg('Camera left'), "camera", "camera"),
    "rs_right": (Msg('Right stick →'), Msg('Camera right'), Msg('Camera right'), "camera", "camera"),
    "ls_click": (Msg('Left stick press'), Msg('Sprint'), Msg('Horn'), "move", "drive"),
    "rs_click": (Msg('Right stick press'), Msg('Look back (when aiming — zoom)'), Msg('Look behind'),
                 "camera", "camera"),
    "a": ("A", Msg('Jump, climb; in menus — "accept"'), Msg('Handbrake; in menus — "accept"'), "move", "drive"),
    "b": ("B", Msg('Crouch; in menus — "back"'), Msg('Duck, headlights; in menus — "back"'), "move", "drive"),
    "x": ("X", Msg('Reload, melee'), Msg('X button: what it does in vehicles is not known'), "combat", "other"),
    "y": ("Y", Msg('Interact, enter vehicle'), Msg('Exit vehicle'), "actions", "actions"),
    "lb": ("LB", Msg('Weapon wheel (hold), holster weapon'), Msg('Weapon wheel'), "combat", "combat"),
    "rb": ("RB", Msg('Cover'), Msg('Shoot from vehicle'), "combat", "combat"),
    "lt": ("LT", Msg('Aim'), Msg('Brake, reverse'), "combat", "drive"),
    "rt": ("RT", Msg('Shoot'), Msg('Throttle'), "combat", "drive"),
    "dpad_up": (Msg('D-pad ↑'), Msg('Phone'), Msg('Phone'), "menus", "menus"),
    "dpad_down": (Msg('D-pad ↓'), Msg('Interface and mission'), Msg('Interface and mission'), "menus", "menus"),
    "dpad_left": (Msg('D-pad ←'), Msg('Radio menu'), Msg('Radio menu'), "menus", "menus"),
    "dpad_right": (Msg('D-pad →'), Msg('Partner menu'), Msg('Partner menu'), "menus", "menus"),
    "menu": ("Menu", Msg('Pause'), Msg('Pause'), "menus", "menus"),
    "view": ("View", Msg('Map'), Msg('Map'), "menus", "menus"),
}
CATEGORIES = (
    ("move", Msg('Movement')), ("drive", Msg('Driving')), ("combat", Msg('Weapons and combat')), ("actions", Msg('Actions')),
    ("camera", Msg('Camera')), ("menus", Msg('Phone, map and menus')), ("other", Msg('Other')),
)

# kbm.rs, in the code's order: (key, pad input).
SHARED = (
    ("A", "ls_left"), ("D", "ls_right"), ("Space", "a"), ("F", "y"), ("R", "x"), ("Tab", "lb"), ("C", "rs_click"),
    ("Esc", "menu"), ("P", "menu"), ("M", "view"), ("Up", "dpad_up"), ("Down", "dpad_down"), ("Left", "dpad_left"),
    ("Right", "dpad_right"), ("Enter", "a"), ("Back", "b"), ("Z", "dpad_down"), ("Y", "y"), ("I", "rs_up"),
    ("K", "rs_down"), ("J", "rs_left"), ("L", "rs_right"),
)
FOOT_ONLY = (
    ("W", "ls_up"), ("S", "ls_down"), ("Mouse1", "rt"), ("Mouse2", "lt"), ("LShift", "ls_click"), ("LCtrl", "b"),
    ("Q", "rb"), ("E", "y"),
)
VEHICLE_ONLY = (
    ("W", "rt"), ("S", "lt"), ("LShift", "ls_up"), ("Num8", "ls_up"), ("LCtrl", "ls_down"), ("Num5", "ls_down"),
    ("Num4", "ls_left"), ("Num6", "ls_right"), ("E", "ls_click"), ("Mouse1", "rb"), ("X", "b"), ("H", "b"),
    ("Q", "dpad_left"),
)
# gameinput.rs FALLBACK_BUTTONS, then fallback()'s triggers and sticks: the one table of LEONIDA_KBM=classic.
CLASSIC = (
    ("Esc", "menu"), ("Tab", "view"), ("Enter", "a"), ("Space", "a"), ("Back", "b"), ("R", "b"), ("X", "x"),
    ("Y", "y"), ("F", "y"), ("Up", "dpad_up"), ("Down", "dpad_down"), ("Left", "dpad_left"), ("Right", "dpad_right"),
    ("Q", "lb"), ("E", "rb"), ("LShift", "ls_click"), ("C", "rs_click"), ("H", "rs_click"), ("LCtrl", "ls_click"),
    ("Z", "lt"), ("Mouse2", "lt"), ("V", "rt"), ("Mouse1", "rt"), ("D", "ls_right"), ("A", "ls_left"),
    ("W", "ls_up"), ("S", "ls_down"), ("L", "rs_right"), ("J", "rs_left"), ("I", "rs_up"), ("K", "rs_down"),
)
LAYOUTS = ("gta", "classic")
CONTEXTS = ("foot", "vehicle")

# What a key of the tables does beyond its pad input (kbm.rs and gameinput.rs).
KEY_NOTES = {
    "Esc": Msg('The Esc key itself also releases the mouse from the game window — remapping does not change that.'),
    "F": Msg('While the runtime does not know where the player is, this button also brings back the on-foot keys after Caps Lock.'),
    "Mouse1": Msg('The click with which the game window captures the mouse does not reach the game.'),
    "I": Msg('Left over from the earlier layout: in GTA V there is nothing on this key.'),
    "J": Msg('Left over from the earlier layout: in GTA V there is nothing on this key.'),
    "K": Msg('Left over from the earlier layout: in GTA V there is nothing on this key.'),
    "L": Msg('Left over from the earlier layout: in GTA V there is nothing on this key.'),
    "Y": Msg("Left over from the earlier layout (the gamepad's Y button)."),
    "Num8": Msg('Like left Shift in vehicles (the aircraft keys in GTA V).'),
    "Num5": Msg('Like left Ctrl in vehicles (the aircraft keys in GTA V).'),
}


# Keys whose purpose kbm.rs gives beside their pad input ("Phone and menus: accept, back"): the same button, said
# the way the key is meant, and filed with the menus.
KEY_DOES = {
    ("Enter", "foot"): Msg('"Accept" in menus and the phone (the A button: in game — jump)'),
    ("Enter", "vehicle"): Msg('"Accept" in menus and the phone (the A button: in game — handbrake)'),
    ("Back", "foot"): Msg('"Back" in menus and the phone (the B button: in game — crouch)'),
    ("Back", "vehicle"): Msg('"Back" in menus and the phone (the B button: in game — duck, headlights)'),
}
KEY_CATEGORY = {"Enter": "menus", "Back": "menus"}


def tables(layout: str) -> dict:
    """{"foot": ((key, pad), ...), "vehicle": (...)} of a layout."""
    if layout == "classic":
        return {"foot": CLASSIC, "vehicle": CLASSIC}
    return {"foot": SHARED + FOOT_ONLY, "vehicle": SHARED + VEHICLE_ONLY}


def table_keys(layout: str) -> list[str]:
    """The keys of a layout's tables (each is an action): on-foot ones first, in the code's order."""
    found: list[str] = []
    for context in CONTEXTS:
        for key, _pad in tables(layout)[context]:
            if key not in found:
                found.append(key)
    return found


def pad_of(layout: str, context: str, key: str) -> str | None:
    for known, pad in tables(layout)[context]:
        if known == key:
            return pad
    return None


def meaning(layout: str, context: str, key: str | None) -> str | None:
    """What the layout key `key` does in `context` (Russian), None when nothing."""
    pad = pad_of(layout, context, key) if key else None
    if pad is None:
        return None
    return KEY_DOES.get((key, context)) or PAD[pad][1 if context == "foot" else 2]


def both_meanings(layout: str, key: str | None) -> str:
    """"Пешком: ...; в транспорте: ..." of a layout key, for a list of changes."""
    if key is None:
        return Msg('nothing')
    foot, vehicle = meaning(layout, "foot", key), meaning(layout, "vehicle", key)
    if foot is None and vehicle is None:
        return Msg('nothing')
    if foot == vehicle:
        return foot
    return tr('on foot: {0}; in vehicles: {1}', (foot or Msg('nothing')), (vehicle or Msg('nothing')))


def layout_rows(layout: str) -> list[dict]:
    """One row per layout key, with both meanings side by side (the two keyboard tabs show these)."""
    rows = []
    for key in table_keys(layout):
        row = {"key": key, "label": label(key), "note": KEY_NOTES.get(key)}
        for context in CONTEXTS:
            pad = pad_of(layout, context, key)
            if pad is None:
                row[context] = None
                continue
            shown, _foot, _vehicle, cat_foot, cat_vehicle = PAD[pad]
            row[context] = {
                "pad": pad, "button": shown, "does": meaning(layout, context, key),
                "category": KEY_CATEGORY.get(key) or (cat_foot if context == "foot" else cat_vehicle),
                "same_as": [k for k, p in tables(layout)[context] if p == pad and k != key],
            }
        rows.append(row)
    return rows


# ---------------------------------------------------------------- the options

OPTIONS = {
    "mouse_sensitivity": {"kind": "number", "default": 1.0, "min": 0.1, "max": 10.0, "digits": 2,
                          "env": "LEONIDA_MOUSE_SENSITIVITY", "label": Msg('Mouse sensitivity'), "group": "mouse"},
    "mouse_invert_y": {"kind": "bool", "default": False, "env": "LEONIDA_MOUSE_INVERT_Y", "set": "1",
                       "label": Msg('Invert vertical'), "group": "mouse"},
    "mouse_curve": {"kind": "number", "default": 0.6, "min": 0.2, "max": 2.0, "digits": 2,
                    "env": "LEONIDA_MOUSE_CURVE", "label": Msg('Response curve'), "group": "mouse"},
    "mouse_deadzone": {"kind": "number", "default": 0.24, "min": 0.0, "max": 0.9, "digits": 2,
                       "env": "LEONIDA_MOUSE_DEADZONE", "label": Msg('Initial stick deflection'), "group": "mouse"},
    "mouse_look": {"kind": "bool", "default": True, "env": "LEONIDA_MOUSE_LOOK", "set": "0",
                   "label": Msg('Mouse look'), "group": "mouse"},
    "kbm_layout": {"kind": "choice", "default": "gta", "choices": LAYOUTS, "env": "LEONIDA_KBM",
                   "values": {"classic": "classic"}, "label": Msg('Keyboard layout'), "group": "keyboard"},
    "kbm_drive": {"kind": "choice", "default": "auto", "choices": ("auto", "on", "off"), "env": "LEONIDA_KBM_DRIVE",
                  "values": {"on": "on", "off": "off"}, "label": Msg('Vehicle table'), "group": "keyboard"},
    "kbm_settle_ms": {"kind": "int", "default": 400, "min": 0, "max": 3000, "env": "LEONIDA_KBM_SETTLE_MS",
                      "label": Msg('Pause when the table changes'), "group": "keyboard"},
    "prompts": {"kind": "choice", "default": "auto", "choices": ("auto", "keyboard", "xbox", "playstation"),
                "env": "LEONIDA_PROMPTS", "values": {"keyboard": "keyboard", "xbox": "xbox",
                                                     "playstation": "playstation"},
                "label": Msg('Button prompts'), "group": "prompts"},
    "prompts_live": {"kind": "bool", "default": True, "env": "LEONIDA_PROMPTS_LIVE", "set": "0",
                     "label": Msg('Prompts change on the fly'), "group": "prompts"},
    "one_pad": {"kind": "bool", "default": True, "env": "LEONIDA_ONE_PAD", "set": "0",
                "label": Msg('All devices — one player'), "group": "gamepad"},
}
GROUP_OPTIONS = {group: tuple(name for name, spec in OPTIONS.items() if spec["group"] == group)
                 for group in ("mouse", "keyboard", "prompts", "gamepad")}


def _number_text(value: float, digits: int = 2) -> str:
    """1.5 -> "1.5", 0.30000001 -> "0.3", 2.0 -> "2": what the runtime's f32 parse reads back the same."""
    text = f"{round(float(value), digits):.{digits}f}".rstrip("0").rstrip(".")
    return text if text not in ("", "-0") else "0"


def _shown_number(value: float) -> str:
    """The number as the interface writes it: "1.5" in English, "1,5" in Russian."""
    text = _number_text(value, 2)
    return text.replace(".", ",") if common.language() == "ru" else text


def _default(name: str):
    return OPTIONS[name]["default"]


def parse_option(name: str, value):
    """`value` for the option `name` as the page sent it; ApiError (400, Russian) when it is not one."""
    spec = OPTIONS.get(name) if isinstance(name, str) else None
    if spec is None:
        raise ApiError(tr('No such control setting: "{0}".', (name)))
    title = spec["label"]
    kind = spec["kind"]
    if kind == "bool":
        if isinstance(value, bool):
            return value
        raise ApiError(tr('"{0}": the value must be "yes" or "no".', (title)))
    if kind == "choice":
        if isinstance(value, str) and value in spec["choices"]:
            return value
        raise ApiError(tr('"{0}": no such value. Possible: {1}.', (title), (', '.join(spec['choices']))))
    if isinstance(value, str):
        try:
            value = float(value.strip().replace(",", "."))
        except ValueError:
            raise ApiError(tr('"{0}": a number is needed.', (title))) from None
    if isinstance(value, bool) or not isinstance(value, (int, float)) or value != value or value in (
            float("inf"), float("-inf")):
        raise ApiError(tr('"{0}": a number is needed.', (title)))
    if kind == "int":
        if float(value) != int(value):
            raise ApiError(tr('"{0}": an integer is needed.', (title)))
        value = int(value)
    if value < spec["min"] or value > spec["max"]:
        raise ApiError(tr('"{0}": allowed from {1} to {2}.', (title), (_shown_number(spec['min'])), (_shown_number(spec['max']))))
    return value if kind == "int" else round(float(value), spec.get("digits", 2))


def _lenient_option(name: str, value):
    """A stored value read back: what parse_option accepts, a number out of range clamped, else the default."""
    spec = OPTIONS[name]
    if spec["kind"] in ("number", "int") and isinstance(value, (int, float)) and not isinstance(value, bool) \
            and value == value and value not in (float("inf"), float("-inf")):
        value = min(max(value, spec["min"]), spec["max"])
    try:
        return parse_option(name, value)
    except ApiError:
        return _default(name)


# ---------------------------------------------------------------- the remap

def stands(mapping: dict, key: str) -> str | None:
    """The layout key the pressed key `key` stands for (None: nothing)."""
    return mapping.get(key, key)


def keys_for(mapping: dict, target: str) -> list[str]:
    """The keys that stand for the layout key `target`: the key itself first when it still does."""
    found = [key for key in KEY_NAMES if stands(mapping, key) == target]
    found.sort(key=lambda key: (key != target, _ORDER[key]))
    return found


def normalised(mapping: dict) -> dict:
    """The mapping without keys that stand for themselves, in kbm.rs's key order."""
    return {key: mapping[key] for key in sorted(mapping, key=lambda k: _ORDER[k]) if mapping[key] != key}


def pairs_of(mapping: dict) -> list[dict]:
    return [{"from": key, "to": NONE if to is None else to} for key, to in normalised(mapping).items()]


def remap_text(mapping: dict) -> str:
    """LEONIDA_KBM_REMAP's value: "<key>:<as>,..." with "," between pairs (-MoreText splits on ";")."""
    return ",".join(f"{pair['from']}:{pair['to']}" for pair in pairs_of(mapping))


def parse_pairs(pairs, strict: bool = True) -> dict:
    """A mapping from [{"from", "to"}, ...] ("to": a key name, "None", "" or null for nothing). Strict: ApiError on a
    name that is not one or a key named twice on the left; else such pairs are left out, and the last pair on a key
    wins, as the runtime reads it."""
    if not isinstance(pairs, list):
        if strict:
            raise ApiError(Msg('The remap list must be a list of "key → as which" pairs.'))
        return {}
    if strict and len(pairs) > MAX_PAIRS:
        raise ApiError(tr('The list has more than {0} pairs.', (MAX_PAIRS)))
    mapping: dict = {}
    for index, pair in enumerate(pairs, 1):
        source = target = None
        known = isinstance(pair, dict)
        if known:
            source = key_name(pair.get("from"))
            raw = pair.get("to")
            none = raw is None or (isinstance(raw, str) and raw.strip().lower() in ("", "none"))
            target = None if none else key_name(raw)
            known = source is not None and (none or target is not None)
        if not known:
            if strict:
                shown = f"{pair.get('from')}:{pair.get('to')}" if isinstance(pair, dict) else str(pair)
                raise ApiError(tr('Pair {0} ("{1}"): there is no such key in the runtime\'s list.', (index), (shown[:60])))
            continue
        if strict and source in mapping:
            raise ApiError(tr('Key "{0}" is named twice in the list: keep one pair.', (label(source))), key=source)
        mapping[source] = target
    return normalised(mapping)


def parse_text(text: str, strict: bool = True) -> dict:
    """LEONIDA_KBM_REMAP's text ("X:Space,Space:None"; "=" and ";" read too, as in kbm.rs) as a mapping."""
    if not isinstance(text, str):
        raise ApiError(Msg('The remap list must be text.'))
    pairs = []
    for part in re.split(r"[,;]", text):
        part = part.strip()
        if not part:
            continue
        match = re.fullmatch(r"([^:=]*)[:=](.*)", part)
        # (An empty right side does not read in kbm.rs either: "None" is the word for nothing.)
        if match is None or not match.group(2).strip():
            if strict:
                raise ApiError(tr('"{0}" is not a "key:as which" pair (None is written for "nothing").', (part[:60])))
            continue
        pairs.append({"from": match.group(1), "to": match.group(2)})
    return parse_pairs(pairs, strict)


def _release(mapping: dict, key: str, layout: str) -> None:
    """The pressed `key` given up by its action: nothing when it is a key of the tables (it would be its own action
    again otherwise), itself when it is not (a key the tables do not use does nothing anyway)."""
    if key in table_keys(layout):
        mapping[key] = None
    else:
        mapping.pop(key, None)


def rebind(mapping: dict, layout: str, action: str, key: str, replace: str | None = None,
           also: bool = False) -> dict:
    """The mapping with the action of layout key `action` on the pressed key `key`.

    Without `also` the key the action was on (`replace`, else its first one) is given up: it takes over what `key`
    stood for when that was an action of the tables (a swap), else it is released (`_release`). With `also` the action
    keeps its keys and gets `key` beside them (two keys for one action); whatever `key` stood for loses it."""
    new = dict(mapping)
    current = keys_for(new, action)
    old = replace if replace in current else (current[0] if current else None)
    before = stands(new, key)
    if before == action:
        if not also and old is not None and old != key:
            _release(new, old, layout)
        return normalised(new)
    new[key] = action
    if not also and old is not None and old != key:
        if before is not None and before in table_keys(layout):
            new[old] = before
        else:
            _release(new, old, layout)
    return normalised(new)


def unbind(mapping: dict, layout: str, action: str, key: str | None = None) -> dict:
    """The action of layout key `action` without a key (or without `key` only)."""
    new = dict(mapping)
    for held in keys_for(new, action):
        if key is None or held == key:
            _release(new, held, layout)
    return normalised(new)


def reset_action(mapping: dict, layout: str, action: str) -> dict:
    """The action back on its own key: a rebind onto it, so a swap is undone on both sides."""
    new = rebind(mapping, layout, action, action)
    # Other keys that still stand for it (an extra key, or one left by an undone swap) are given up.
    for held in keys_for(new, action):
        if held != action:
            new = dict(new)
            _release(new, held, layout)
    return normalised(new)


def diff(old: dict, new: dict, layout: str) -> dict:
    """What changes between two mappings: each pressed key whose meaning changes, and the actions left with no key or
    given one again."""
    changes = []
    for key in KEY_NAMES:
        was, now = stands(old, key), stands(new, key)
        if was == now:
            continue
        changes.append({"key": key, "label": label(key), "before": was, "after": now,
                        "before_text": both_meanings(layout, was), "after_text": both_meanings(layout, now)})
    lost, found = [], []
    for action in table_keys(layout):
        had, has = bool(keys_for(old, action)), bool(keys_for(new, action))
        if had and not has:
            lost.append({"action": action, "text": both_meanings(layout, action)})
        elif has and not had:
            found.append({"action": action, "text": both_meanings(layout, action)})
    return {"changes": changes, "lost": lost, "restored": found}


def key_warnings(key: str) -> list[str]:
    """What the user should know about putting an action on the pressed key `key`."""
    shown = label(key)
    out = []
    if key in ALT_HELD_BACK:
        out.append(tr('With Alt held {0} does not work: Alt+{1} stays a Windows shortcut.', (shown), (shown)))
    if key in ("LAlt", "RAlt"):
        out.append(Msg('While Alt is held, Tab, Enter, Space and Esc do not reach the game, and Alt+Tab will switch windows.'))
    if key == "Caps":
        out.append(Msg('Caps Lock will stop switching between on-foot and vehicle keys by hand (that is needed only when the runtime does not know where the player is).'))
    if key in RESERVED:
        out.append(tr('The runtime itself reads {0}: it {1}. A press will do both.', (shown), (RESERVED[key])))
    if key.startswith("Num"):
        out.append(Msg('Numpad keys are read with Num Lock on: without it Windows gives them as arrows and Home, End, Page Up, Page Down.'))
    if key == "Esc":
        out.append(KEY_NOTES["Esc"])
    if key in ("Mouse3", "Mouse4", "Mouse5"):
        out.append(Msg('The runtime reads the middle and side mouse buttons only when something is assigned to them.'))
    return out


def analyse(mapping: dict, layout: str) -> dict:
    """The remap as the page shows it: the pairs, the runtime's text, and what is worth a flag."""
    actions = table_keys(layout)
    swaps, idle, shared, unbound, warnings = [], [], [], [], []
    for key, to in normalised(mapping).items():
        if to is not None and stands(mapping, to) == key and _ORDER[key] < _ORDER[to]:
            swaps.append([key, to])
        if to is not None and to not in actions:
            idle.append({"key": key, "to": to})
            warnings.append(tr('{0} → {1}: in this layout there is nothing on {2}, so {3} will do nothing.', (label(key)), (label(to)), (label(to)), (label(key))))
    for action in actions:
        held = keys_for(mapping, action)
        if len(held) > 1:
            shared.append({"action": action, "keys": held})
        elif not held:
            unbound.append(action)
            warnings.append(tr('Without a key: {0} (default {1}).', (both_meanings(layout, action)), (label(action))))
    if layout == "classic" and mapping:
        warnings.append(Msg('The classic layout is on: the same pairs remap the keys of its single table, and mean something else there.'))
    for key, to in normalised(mapping).items():
        if to is not None and to in actions:
            for text in key_warnings(key):
                if text not in warnings:
                    warnings.append(text)
    return {"pairs": pairs_of(mapping), "text": remap_text(mapping), "swaps": swaps, "shared": shared,
            "unbound": unbound, "idle": idle, "warnings": warnings}


# ---------------------------------------------------------------- the settings file

def normalise(raw) -> dict:
    """The stored settings, every option valid (an unknown or broken value is its default) and the remap a
    mapping."""
    raw = raw if isinstance(raw, dict) else {}
    settings = {name: _lenient_option(name, raw.get(name, spec["default"])) for name, spec in OPTIONS.items()}
    settings["remap"] = parse_pairs(raw.get("remap", []), strict=False)
    return settings


def serialise(settings: dict) -> dict:
    data = {"version": VERSION}
    data.update({name: settings[name] for name in OPTIONS})
    data["remap"] = pairs_of(settings["remap"])
    return data


def load(ctx) -> dict:
    return normalise(ctx.read_json(FILE, {}))


def _change(ctx, change) -> object:
    """Reads, changes and writes the settings under the context's lock; returns what change(settings) returns."""
    box = {}

    def apply(raw):
        settings = normalise(raw)
        box["result"] = change(settings)
        return serialise(settings)

    ctx.update_json(FILE, {}, apply)
    return box.get("result")


def env_of(settings: dict) -> dict:
    """The LEONIDA_* variables that differ from the runtime's defaults."""
    out = {}
    for name, spec in OPTIONS.items():
        value = settings[name]
        if value == spec["default"]:
            continue
        if spec["kind"] == "bool":
            out[spec["env"]] = spec["set"]
        elif spec["kind"] == "choice":
            out[spec["env"]] = spec["values"][value]
        elif spec["kind"] == "int":
            out[spec["env"]] = str(int(value))
        else:
            text = _number_text(value, spec["digits"])
            if text != _number_text(spec["default"], spec["digits"]):
                out[spec["env"]] = text
    text = remap_text(settings["remap"])
    if text:
        out["LEONIDA_KBM_REMAP"] = text
    return out


def env(ctx) -> dict:
    """Cross-module: {LEONIDA_X: value} of every control setting that differs from the runtime's default."""
    return env_of(load(ctx))


def more_text(ctx) -> list[str]:
    """Cross-module (config.play_command adds these to -MoreText, joined with ";"): ["LEONIDA_X=value", ...]."""
    return [f"{name}={value}" for name, value in sorted(env(ctx).items())]


def changed_options(settings: dict) -> list[str]:
    return [name for name, spec in OPTIONS.items() if settings[name] != spec["default"]]


# ---------------------------------------------------------------- what the page is told

def _wired(ctx, words: list[str]) -> dict:
    """Whether the start command config.play_command builds carries these words in its -MoreText."""
    config = ctx.module("config")
    if config is None or not hasattr(config, "play_command"):
        return {"known": False, "ok": None, "reason": Msg('The "Graphics" section did not load: the launch command cannot be checked.')}
    try:
        argv = [str(word) for word in config.play_command(ctx)]
    except ApiError as err:
        return {"known": False, "ok": None, "reason": err.message}
    except Exception as err:  # another module's fault must not break this page
        return {"known": False, "ok": None, "reason": tr('The launch command was not built: {0}: {1}', (type(err).__name__), (err))}
    given = []
    for index, word in enumerate(argv[:-1]):
        if word.lower() == "-moretext":
            given.extend(part.strip() for part in argv[index + 1].split(";") if part.strip())
    missing = [word for word in words if word not in given]
    return {"known": True, "ok": not missing, "missing": missing, "reason": None if not missing else
            Msg('The launch command does not pass these settings to the game yet.')}


def full_state(ctx, settings: dict | None = None, wired: bool = True) -> dict:
    settings = load(ctx) if settings is None else settings
    layout = settings["kbm_layout"]
    mapping = settings["remap"]
    variables = env_of(settings)
    words = [f"{name}={value}" for name, value in sorted(variables.items())]
    return {
        "options": {name: settings[name] for name in OPTIONS},
        "defaults": {name: spec["default"] for name, spec in OPTIONS.items()},
        "changed": changed_options(settings),
        "layout": layout,
        "remap": analyse(mapping, layout),
        "bindings": {action: keys_for(mapping, action) for action in table_keys(layout)},
        "env": variables,
        "more_text": words,
        "wired": _wired(ctx, words) if wired else None,
        "file": os.path.join(ctx.settings_dir, FILE + ".json"),
    }


def schema() -> dict:
    keys = []
    for name in KEY_NAMES:
        full, cap = _LABELS.get(name, (name, name))
        keys.append({"name": name, "label": full, "cap": cap, "ru": _CYRILLIC.get(name)})
    options = {}
    for name, spec in OPTIONS.items():
        options[name] = {key: (list(value) if isinstance(value, tuple) else value)
                         for key, value in spec.items() if key in ("kind", "default", "min", "max", "digits",
                                                                    "choices", "env", "label", "group")}
    return {
        "keys": keys,
        "groups": [{"id": gid, "label": text, "keys": list(names)} for gid, text, names in GROUPS],
        "browser_codes": BROWSER_CODES,
        "numlock_off": NUMLOCK_OFF,
        "mouse_buttons": MOUSE_BUTTONS,
        "reserved": RESERVED,
        "alt_held_back": list(ALT_HELD_BACK),
        "pad": {pad: {"button": value[0], "foot": value[1], "vehicle": value[2]} for pad, value in PAD.items()},
        "categories": [{"id": cid, "label": text} for cid, text in CATEGORIES],
        "layouts": {layout: layout_rows(layout) for layout in LAYOUTS},
        "options": options,
        "mouse_look": {"full_speed": 1600.0, "window_ms": 40, "least_push": 0.004},
        "remap_since": REMAP_SINCE,
    }


# ---------------------------------------------------------------- gamepads (XInput) and prompt movies

class _GamepadState(ctypes.Structure):
    _fields_ = [("wButtons", ctypes.c_ushort), ("bLeftTrigger", ctypes.c_ubyte), ("bRightTrigger", ctypes.c_ubyte),
                ("sThumbLX", ctypes.c_short), ("sThumbLY", ctypes.c_short), ("sThumbRX", ctypes.c_short),
                ("sThumbRY", ctypes.c_short)]


class _XInputState(ctypes.Structure):
    _fields_ = [("dwPacketNumber", ctypes.c_ulong), ("Gamepad", _GamepadState)]


_xinput_lock = threading.Lock()
_xinput = None


def _xinput_get_state():
    """xinput1_4.dll's XInputGetState, loaded once; None when there is none."""
    global _xinput
    with _xinput_lock:
        if _xinput is None:
            try:
                dll = ctypes.WinDLL("xinput1_4.dll")
                function = dll.XInputGetState
                function.argtypes = [ctypes.c_ulong, ctypes.POINTER(_XInputState)]
                function.restype = ctypes.c_ulong
                _xinput = function
            except (OSError, AttributeError):
                _xinput = False
        return _xinput or None


def devices() -> dict:
    """The four XInput slots: connected or not. Nothing else of a pad is read or shown."""
    sony = (Msg('The runtime reads Sony gamepads (DualSense, DualShock 4) itself, directly over USB and Bluetooth: they are visible here only if Steam Input or DS4Windows shows them.'))
    if not common.WINDOWS:
        return {"available": False, "reason": Msg('XInput exists only on Windows.'), "slots": [], "sony": sony,
                "checked": time.time()}
    function = _xinput_get_state()
    if function is None:
        return {"available": False, "reason": Msg('xinput1_4.dll did not load.'), "slots": [], "sony": sony,
                "checked": time.time()}
    slots = []
    for slot in range(4):
        state = _XInputState()
        code = function(slot, ctypes.byref(state))
        slots.append({"slot": slot + 1, "connected": code == 0})
    return {"available": True, "reason": None, "slots": slots, "sony": sony, "checked": time.time()}


GLYPH_MOVIES = (
    ("pc", "pc_prompt_glyphs.gfx", Msg('Keyboard and mouse')),
    ("ps", "ps_prompt_glyphs.gfx", "PlayStation"),
    ("live", "ps_live_prompt_glyphs.gfx", Msg('PlayStation and keyboard, on the fly')),
)


def glyphs(ctx) -> dict:
    """For each runtime build, where the prompt glyph movies are (glyphs.rs `candidates`: beside leonida.exe and up
    to six folders above it)."""
    builds = []
    for build in ("play", "diag"):
        folder = os.path.join(ctx.repo, "d3d12", "target", build)
        exe = os.path.isfile(os.path.join(folder, "leonida.exe"))
        movies = []
        for movie_id, name, title in GLYPH_MOVIES:
            found = None
            at = folder
            for _ in range(7):
                candidate = os.path.join(at, name)
                if os.path.isfile(candidate):
                    found = candidate
                    break
                parent = os.path.dirname(at)
                if parent == at:
                    break
                at = parent
            movies.append({"id": movie_id, "file": name, "title": title, "found": found})
        builds.append({"build": build, "exe": exe, "folder": folder, "movies": movies})
    return {"builds": builds}


# ---------------------------------------------------------------- routes

def _action(body: dict, layout: str, context: str | None = None) -> str:
    action = key_name(common.arg_str(body, "action", max_len=40))
    if action is None or action not in table_keys(layout):
        raise ApiError(Msg('There is no such action in this layout.'))
    if context is not None and pad_of(layout, context, action) is None:
        where = Msg('on foot') if context == "foot" else Msg('in vehicles')
        raise ApiError(tr('Key {0} has no action {1}.', (label(action)), (where)))
    return action


def _key(body: dict, name: str = "key", default=common._MISSING) -> str | None:
    text = common.arg_str(body, name, default=default, max_len=40)
    if text is None or text is default:
        return None
    key = key_name(text)
    if key is None:
        raise ApiError(tr('Key "{0}" is not in the list the runtime understands.', (text[:40])))
    return key


def routes(ctx) -> dict:
    lock = threading.Lock()

    def answer(settings: dict, result: dict | None = None) -> dict:
        state = full_state(ctx, settings)
        if result is not None:
            state["result"] = result
        return state

    def write_mapping(body: dict, compute) -> dict:
        """Computes a new remap from the stored one; with dry_run nothing is written. Answers the state with
        result {changes, lost, restored, warnings, saved}."""
        dry = common.arg_bool(body, "dry_run", False)
        with lock:
            settings = load(ctx)
            layout = settings["kbm_layout"]
            old = settings["remap"]
            new, warnings = compute(old, layout)
            result = diff(old, new, layout)
            result["warnings"] = warnings
            result["text"] = remap_text(new)
            result["saved"] = False
            if dry:
                preview = dict(settings, remap=new)
                state = answer(preview, result)
                state["preview"] = True
                return state
            if new != old:
                def store(stored):
                    stored["remap"] = new
                _change(ctx, store)
                result["saved"] = True
                ctx.changed("controls")
            settings["remap"] = new
            return answer(settings, result)

    def get_state(_query):
        return full_state(ctx)

    def post_option(body):
        values = body.get("values")
        if values is None:
            values = {common.arg_str(body, "name", max_len=40): body.get("value")}
        if not isinstance(values, dict) or not values:
            raise ApiError(Msg('It is not said which setting to change.'))
        parsed = {name: parse_option(name, value) for name, value in values.items()}
        with lock:
            def store(settings):
                settings.update(parsed)
                return dict(settings)
            settings = _change(ctx, store)
        ctx.changed("controls")
        return answer(settings, {"saved": True, "names": list(parsed)})

    def post_bind(body):
        context = common.arg_choice(body, "context", CONTEXTS, "foot")
        also = common.arg_bool(body, "also", False)
        key = _key(body, "key")
        replace = _key(body, "replace", None)

        def compute(old, layout):
            action = _action(body, layout, context)
            return rebind(old, layout, action, key, replace, also), key_warnings(key)
        return write_mapping(body, compute)

    def post_unbind(body):
        key = _key(body, "key", None)

        def compute(old, layout):
            action = _action(body, layout)
            return unbind(old, layout, action, key), []
        return write_mapping(body, compute)

    def post_reset(body):
        what = common.arg_choice(body, "what", ("action", "option", "keys", "keyboard", "mouse", "prompts",
                                                "gamepad", "all"))
        # A reset that wipes the whole key table or everything is done only when the page says it asked first.
        if (what in ("all", "keyboard", "keys") and not common.arg_bool(body, "dry_run", False)
                and body.get("confirm") is not True):
            raise ApiError(Msg('The reset was not confirmed.'), status=400)
        if what in ("action", "keys"):
            def compute(old, layout):
                if what == "keys":
                    return {}, []
                return reset_action(old, layout, _action(body, layout)), []
            return write_mapping(body, compute)
        if what == "option":
            names = (common.arg_choice(body, "name", tuple(OPTIONS)),)
        elif what == "all":
            names = tuple(OPTIONS)
        else:
            names = GROUP_OPTIONS[what]
        clear_keys = what in ("keyboard", "all")
        if common.arg_bool(body, "dry_run", False):
            settings = load(ctx)
            settings.update({name: _default(name) for name in names})
            if clear_keys:
                settings["remap"] = {}
            state = answer(settings, {"saved": False, "names": list(names)})
            state["preview"] = True
            return state
        with lock:
            def store(settings):
                settings.update({name: _default(name) for name in names})
                if clear_keys:
                    settings["remap"] = {}
                return dict(settings)
            settings = _change(ctx, store)
        ctx.changed("controls")
        return answer(settings, {"saved": True, "names": list(names)})

    def post_remap(body):
        if "pairs" in body:
            mapping = parse_pairs(body.get("pairs"))
        else:
            mapping = parse_text(common.arg_str(body, "text", max_len=4000))

        def compute(_old, _layout):
            warnings = []
            for key, to in mapping.items():
                if to is not None:
                    warnings.extend(text for text in key_warnings(key) if text not in warnings)
            return mapping, warnings
        return write_mapping(body, compute)

    return {
        ("GET", "/api/controls/schema"): lambda _query: schema(),
        ("GET", "/api/controls/state"): get_state,
        ("POST", "/api/controls/option"): post_option,
        ("POST", "/api/controls/bind"): post_bind,
        ("POST", "/api/controls/unbind"): post_unbind,
        ("POST", "/api/controls/reset"): post_reset,
        ("POST", "/api/controls/remap"): post_remap,
        ("GET", "/api/controls/devices"): lambda _query: devices(),
        ("GET", "/api/controls/glyphs"): lambda _query: glyphs(ctx),
    }


def state(ctx) -> dict:
    """This module's part of GET /api/state: one small file read."""
    settings = load(ctx)
    mapping = settings["remap"]
    return {
        "changed": len(changed_options(settings)) + len(mapping),
        "layout": settings["kbm_layout"],
        "remap_pairs": len(mapping),
        "more_text": [f"{name}={value}" for name, value in sorted(env_of(settings).items())],
    }
