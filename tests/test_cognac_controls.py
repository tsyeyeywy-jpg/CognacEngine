#!/usr/bin/env python3
"""The Cognac Launcher's controls: launcher/cognac/backend/controls.py and web/js/pages/controls.js.

    python -I tests/test_cognac_controls.py

Nothing of the user's is read or written: every test that keeps settings has a folder of its own in the temp folder
(common.Context with settings_dir, can_run False), nothing is started but Node (the page's key mapping) and, on
Windows, scripts/play-d3d12.ps1 -DryRun on an empty stand-in for the game's executable, and nothing goes online.

Covered: the copies of the runtime's key tables are still kbm.rs's and gameinput.rs's; key names and the browser's
codes and mouse buttons map to them (in Python, and through the page's own keyNameOf under Node); the pairs a
rebinding writes for a swap, a move to a free key, a move onto a key another action left, an extra key, a key made
nothing and a reset, and what the runtime then makes of each key (read as kbm.rs Remap::parse reads it); the
flags of a list (swaps, two keys on one action, an action without a key, a key that stands for nothing); the
LEONIDA_ variables only where they differ from the defaults, in the shape -MoreText takes; the checks of every
option's range; the routes and their dry runs; the state written and read back; the gamepad and glyph look-ups.
"""
from __future__ import annotations

import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
COGNAC = os.path.join(REPO, "launcher", "cognac")
PAGE = os.path.join(COGNAC, "web", "js", "pages", "controls.js")
KBM = os.path.join(REPO, "d3d12", "crates", "leonida-hle", "src", "modules", "gameinput", "kbm.rs")
GAMEINPUT = os.path.join(REPO, "d3d12", "crates", "leonida-hle", "src", "modules", "gameinput.rs")
PLAY = os.path.join(REPO, "scripts", "play-d3d12.ps1")
NODE = shutil.which("node")
POWERSHELL = shutil.which("powershell.exe") or shutil.which("pwsh")


def _load(name: str, path: str):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


controls = _load("cognac_controls", os.path.join(COGNAC, "backend", "controls.py"))
common = sys.modules["cognac_common"]
ApiError = common.ApiError


# ---------------------------------------------------------------- the runtime, as kbm.rs reads the list

def runtime_remap(text: str) -> tuple[dict, list]:
    """kbm.rs Remap::parse: pairs split on "," or ";", each split once on ":" or "="; "None" for nothing; the last
    pair on a key counts; what does not read is given back."""
    remap, unread = {}, []
    for pair in (part.strip() for part in re.split(r"[,;]", text)):
        if not pair:
            continue
        match = re.match(r"([^:=]*)[:=](.*)", pair)
        key = controls.key_name(match.group(1)) if match else None
        stands = match.group(2).strip() if match else ""
        target = None if stands.lower() == "none" else controls.key_name(stands)
        if key is None or (target is None and stands.lower() != "none"):
            unread.append(pair)
            continue
        remap[key] = target
    return remap, unread


def does(text: str, key: str, context: str, layout: str = "gta") -> str | None:
    """The pad input a key pressed gives with LEONIDA_KBM_REMAP=text."""
    remap, unread = runtime_remap(text)
    assert not unread, unread
    stands = remap.get(key, key)
    return controls.pad_of(layout, context, stands) if stands else None


# ---------------------------------------------------------------- the runtime's own tables, read from its code

VK = {"VK_SPACE": "Space", "VK_ENTER_EXIT": "F", "VK_TAB": "Tab", "VK_ESCAPE": "Esc", "VK_UP": "Up",
      "VK_DOWN": "Down", "VK_LEFT": "Left", "VK_RIGHT": "Right", "VK_RETURN": "Enter", "VK_BACK": "Back",
      "VK_MOUSE_LEFT": "Mouse1", "VK_MOUSE_RIGHT": "Mouse2", "VK_LSHIFT": "LShift", "VK_LCONTROL": "LCtrl",
      "VK_NUMPAD8": "Num8", "VK_NUMPAD5": "Num5", "VK_NUMPAD4": "Num4", "VK_NUMPAD6": "Num6",
      "0x1B": "Esc", "0x09": "Tab", "0x0D": "Enter", "0x20": "Space", "0x08": "Back", "0x26": "Up", "0x28": "Down",
      "0x25": "Left", "0x27": "Right", "0xA0": "LShift", "0xA2": "LCtrl"}
TO = {"LeftX(-1.0)": "ls_left", "LeftX(1.0)": "ls_right", "LeftY(1.0)": "ls_up", "LeftY(-1.0)": "ls_down",
      "RightX(-1.0)": "rs_left", "RightX(1.0)": "rs_right", "RightY(1.0)": "rs_up", "RightY(-1.0)": "rs_down",
      "LeftTrigger": "lt", "RightTrigger": "rt", "A": "a", "B": "b", "X": "x", "Y": "y", "LEFT_SHOULDER": "lb",
      "RIGHT_SHOULDER": "rb", "LEFT_STICK": "ls_click", "RIGHT_STICK": "rs_click", "MENU": "menu", "VIEW": "view",
      "UP": "dpad_up", "DOWN": "dpad_down", "LEFT": "dpad_left", "RIGHT": "dpad_right"}


def _key_of(word: str) -> str:
    if word.startswith("b'"):
        return word[2]
    return VK[word]


def _code(path: str) -> str:
    with open(path, encoding="utf-8") as f:
        return "\n".join(line.split("//")[0] for line in f.read().splitlines())


def rust_binds(source: str, name: str) -> tuple:
    block = re.search(rf"const {name}: &\[Bind\] = &\[(.*?)\n\];", source, re.S).group(1)
    found = []
    for key, to in re.findall(r"\((b'.'|VK_[A-Z0-9_]+), To::([A-Za-z]+(?:\([^)]*\))?)\)", block):
        button = re.fullmatch(r"Button\(([A-Z_]+)\)", to)
        found.append((_key_of(key), TO[button.group(1)] if button else TO[to]))
    return tuple(found)


@unittest.skipUnless(os.path.isfile(KBM) and os.path.isfile(GAMEINPUT), "needs the runtime's sources (d3d12/)")
class TablesAreTheRuntimes(unittest.TestCase):
    def test_the_three_tables_are_kbm_rs(self):
        source = _code(KBM)
        self.assertEqual(rust_binds(source, "SHARED"), controls.SHARED)
        self.assertEqual(rust_binds(source, "FOOT_ONLY"), controls.FOOT_ONLY)
        self.assertEqual(rust_binds(source, "VEHICLE_ONLY"), controls.VEHICLE_ONLY)

    def test_the_key_names_are_kbm_rs(self):
        block = re.search(r"const KEY_NAMES: &\[\(&str, u8\)\] = &\[(.*?)\n\];", _code(KBM), re.S).group(1)
        self.assertEqual(tuple(re.findall(r'\("([A-Za-z0-9]+)",', block)), controls.NAMED)
        self.assertEqual(len(controls.KEY_NAMES), 26 + 10 + 12 + 10 + len(controls.NAMED))

    def test_the_classic_table_is_gameinput_rs(self):
        source = _code(GAMEINPUT)
        block = re.search(r"const FALLBACK_BUTTONS: \[\(u8, u32\); \d+\] = \[(.*?)\n\];", source, re.S).group(1)
        buttons = [(_key_of(key), TO[bit]) for key, bit in
                   re.findall(r"\((0x[0-9A-F]{2}|b'.'), ([A-Z_]+)\)", block)]
        body = re.search(r"fn fallback\(keys: &\[KeyState\]\) -> PadState \{(.*?)\n\}", source, re.S).group(1)
        axes = []
        for trigger, a, b in re.findall(r"(left_trigger|right_trigger): f32::max\(on\((b'.'|VK_\w+)\), "
                                        r"on\((b'.'|VK_\w+)\)\)", body):
            pad = "lt" if trigger == "left_trigger" else "rt"
            axes += [(_key_of(a), pad), (_key_of(b), pad)]
        names = {"left_x": ("ls_right", "ls_left"), "left_y": ("ls_up", "ls_down"),
                 "right_x": ("rs_right", "rs_left"), "right_y": ("rs_up", "rs_down")}
        for axis, plus, minus in re.findall(r"(left_x|left_y|right_x|right_y): on\((b'.')\) - on\((b'.')\)", body):
            axes += [(_key_of(plus), names[axis][0]), (_key_of(minus), names[axis][1])]
        self.assertEqual(len(axes), 12)
        self.assertEqual(sorted(buttons + axes), sorted(controls.CLASSIC))
        self.assertEqual(tuple(buttons), controls.CLASSIC[:len(buttons)])

    def test_every_table_key_has_a_name_and_every_pad_input_a_meaning(self):
        for layout in controls.LAYOUTS:
            for context, table in controls.tables(layout).items():
                keys = [key for key, _pad in table]
                self.assertEqual(len(keys), len(set(keys)), (layout, context))
                for key, pad in table:
                    self.assertIn(key, controls.KEY_NAMES)
                    self.assertIn(pad, controls.PAD)
        # Every pad input has its two meanings and a known category.
        categories = {cid for cid, _label in controls.CATEGORIES}
        for pad, (shown, foot, vehicle, cat_foot, cat_vehicle) in controls.PAD.items():
            self.assertTrue(shown and foot and vehicle, pad)
            self.assertIn(cat_foot, categories)
            self.assertIn(cat_vehicle, categories)


# ---------------------------------------------------------------- names

class KeyNames(unittest.TestCase):
    def test_names_read_in_either_case(self):
        for text, name in [("A", "A"), ("z", "Z"), ("0", "0"), ("F1", "F1"), ("f12", "F12"), ("num9", "Num9"),
                           ("ENTER", "Enter"), (" Tab ", "Tab"), ("lshift", "LShift"), ("RCTRL", "RCtrl"),
                           ("mouse5", "Mouse5"), ("Grave", "Grave"), ("pageDown", "PageDown")]:
            self.assertEqual(controls.key_name(text), name, text)
        for text in ["", "F0", "F13", "Num", "Num10", "Mouse6", "None", "Shift", "AB", "?", None, 5]:
            self.assertIsNone(controls.key_name(text), text)

    def test_browser_codes_and_mouse_buttons(self):
        codes = controls.BROWSER_CODES
        for code, name in [("KeyW", "W"), ("Digit7", "7"), ("F11", "F11"), ("Numpad5", "Num5"),
                           ("NumpadEnter", "Enter"), ("Space", "Space"), ("Escape", "Esc"), ("Backspace", "Back"),
                           ("ShiftLeft", "LShift"), ("ShiftRight", "RShift"), ("ControlLeft", "LCtrl"),
                           ("ControlRight", "RCtrl"), ("AltLeft", "LAlt"), ("AltRight", "RAlt"),
                           ("CapsLock", "Caps"), ("ArrowUp", "Up"), ("PageDown", "PageDown"), ("Comma", "Comma"),
                           ("BracketLeft", "LBracket"), ("BracketRight", "RBracket"), ("Equal", "Equals"),
                           ("Backquote", "Grave"), ("Quote", "Quote")]:
            self.assertEqual(codes[code], name, code)
        for code in ["IntlBackslash", "NumpadAdd", "MetaLeft", "ContextMenu", "NumpadDecimal"]:
            self.assertNotIn(code, codes)
        self.assertEqual(controls.MOUSE_BUTTONS, {"0": "Mouse1", "1": "Mouse3", "2": "Mouse2", "3": "Mouse4",
                                                  "4": "Mouse5"})
        # Every name the runtime knows can be pressed in the page, and nothing else comes out of it.
        reachable = set(codes.values()) | set(controls.MOUSE_BUTTONS.values())
        self.assertEqual(reachable, set(controls.KEY_NAMES))
        off = {name for name in controls.NUMLOCK_OFF.values() if name}
        self.assertLessEqual(off, set(controls.KEY_NAMES))

    def test_every_key_has_a_label_and_a_group(self):
        grouped = [name for _gid, _label, names in controls.GROUPS for name in names]
        self.assertEqual(sorted(grouped), sorted(controls.KEY_NAMES))
        schema = controls.schema()
        self.assertEqual([k["name"] for k in schema["keys"]], list(controls.KEY_NAMES))
        self.assertTrue(all(k["label"] and k["cap"] for k in schema["keys"]))
        self.assertEqual(next(k for k in schema["keys"] if k["name"] == "W")["ru"], "Ц")
        json.loads(common.to_json(schema))


@unittest.skipUnless(NODE, "needs Node for the page's own key mapping")
class ThePagesMapping(unittest.TestCase):
    """keyNameOf, mouseNameOf, stickOf and the logarithmic sensitivity of controls.js, run under Node."""

    def run_page(self, calls: list) -> list:
        with tempfile.TemporaryDirectory() as tmp:
            schema_path = os.path.join(tmp, "schema.json")
            with open(schema_path, "w", encoding="utf-8", newline="\n") as f:
                f.write(common.to_json(controls.schema()))
            script = os.path.join(tmp, "run.mjs")
            with open(script, "w", encoding="utf-8", newline="\n") as f:
                f.write(
                    "import { readFileSync } from 'node:fs';\n"
                    "import { pathToFileURL } from 'node:url';\n"
                    "const page = await import(pathToFileURL(process.argv[2]).href);\n"
                    "const schema = JSON.parse(readFileSync(process.argv[3], 'utf8'));\n"
                    "const calls = JSON.parse(readFileSync(process.argv[4], 'utf8'));\n"
                    "const out = calls.map(([fn, arg]) => fn === 'key' ? page.keyNameOf(arg, schema)\n"
                    "  : fn === 'mouse' ? page.mouseNameOf(arg, schema)\n"
                    "  : fn === 'stick' ? page.stickOf(arg.speed, arg.tune, schema.mouse_look)\n"
                    "  : fn === 'sens' ? page.sensFromPos(arg) : page.posFromSens(arg));\n"
                    "console.log(JSON.stringify(out));\n"
                    "if (page.default.id !== 'controls' || typeof page.default.mount !== 'function') process.exit(3);\n")
            calls_path = os.path.join(tmp, "calls.json")
            with open(calls_path, "w", encoding="utf-8", newline="\n") as f:
                json.dump(calls, f)
            done = subprocess.run([NODE, script, PAGE, schema_path, calls_path], capture_output=True, text=True,
                                  encoding="utf-8", timeout=60)
            self.assertEqual(done.returncode, 0, done.stderr)
            return json.loads(done.stdout)

    def test_keys_as_the_page_reads_them(self):
        cases = [
            ({"code": "KeyW", "key": "w"}, "W"),
            ({"code": "KeyW", "key": "ц"}, "W"),            # the Russian layout: the key with Ц is W
            ({"code": "KeyZ", "key": "y"}, "Y"),            # German: the key labelled Y is Y, as Windows says
            ({"code": "KeyQ", "key": "A"}, "A"),            # French, with Shift
            ({"code": "Digit1", "key": "!"}, "1"),
            ({"code": "ShiftLeft", "key": "Shift"}, "LShift"),
            ({"code": "ControlRight", "key": "Control"}, "RCtrl"),
            ({"code": "AltLeft", "key": "Alt"}, "LAlt"),
            ({"code": "Numpad8", "key": "8"}, "Num8"),
            ({"code": "Numpad8", "key": "ArrowUp"}, "Up"),  # Num Lock off
            ({"code": "Numpad0", "key": "Insert"}, "Insert"),
            ({"code": "Numpad5", "key": "Clear"}, None),
            ({"code": "NumpadEnter", "key": "Enter"}, "Enter"),
            ({"code": "Backquote", "key": "ё"}, "Grave"),
            ({"code": "BracketLeft", "key": "х"}, "LBracket"),
            ({"code": "Equal", "key": "="}, "Equals"),
            ({"code": "F5", "key": "F5"}, "F5"),
            ({"code": "IntlBackslash", "key": "\\"}, None),
            ({"code": "NumpadAdd", "key": "+"}, None),
            ({"code": "MetaLeft", "key": "Meta"}, None),
            ({"code": "", "key": "Unidentified"}, None),
            ({"code": "", "key": "Shift", "location": 2}, "RShift"),   # an event without a position
            ({"code": "", "key": "Control", "location": 1}, "LCtrl"),
        ]
        got = self.run_page([["key", event] for event, _name in cases])
        self.assertEqual(got, [name for _event, name in cases])

    def test_mouse_buttons_and_the_stick_and_the_slider(self):
        tune = {"sensitivity": 1, "deadzone": 0.24, "curve": 0.6}
        calls = [["mouse", {"button": b}] for b in range(6)]
        calls += [["stick", {"speed": s, "tune": tune}] for s in (0, 5, 7, 400, 1600, 5000)]
        calls += [["stick", {"speed": 800, "tune": {"sensitivity": 2, "deadzone": 0, "curve": 1}}]]
        calls += [["sens", p] for p in (0, 500, 1000)] + [["pos", v] for v in (0.1, 1, 10, 0.01, 50)]
        got = self.run_page(calls)
        self.assertEqual(got[:6], ["Mouse1", "Mouse3", "Mouse2", "Mouse4", "Mouse5", None])

        def stick(speed, sensitivity=1.0, dead=0.24, curve=0.6):    # gameinput.rs MouseLook::step, steady speed
            push = speed / (1600.0 / sensitivity)
            return 0.0 if push < 0.004 else dead + (1 - dead) * min(push, 1.0) ** curve
        for value, speed in zip(got[6:12], (0, 5, 7, 400, 1600, 5000)):
            self.assertAlmostEqual(value, stick(speed), places=6)
        self.assertEqual(got[6:8], [0, 0])
        self.assertAlmostEqual(got[12], 1.0, places=6)
        self.assertEqual(got[13:16], [0.1, 1, 10])
        self.assertEqual(got[16:], [0, 500, 1000, 0, 1000])


# ---------------------------------------------------------------- the remap

class Rebinding(unittest.TestCase):
    L = "gta"

    def text(self, mapping) -> str:
        return controls.remap_text(mapping)

    def check_brief_rule(self, mapping):
        """For each action whose key moved from D to N: "N:D", and "D:None" unless an action's key is now D."""
        pairs = dict(item.split(":") for item in self.text(mapping).split(",") if item)
        for action in controls.table_keys(self.L):
            keys = controls.keys_for(mapping, action)
            if keys == [action]:
                continue
            for key in keys:
                self.assertEqual(pairs.get(key, key), action)
            taken = controls.stands(mapping, action)
            if action not in keys:
                self.assertEqual(pairs.get(action), "None" if taken is None else taken)

    def test_a_swap(self):
        m = controls.rebind({}, self.L, "Space", "Q")
        self.assertEqual(self.text(m), "Q:Space,Space:Q")
        self.check_brief_rule(m)
        # Q jumps on foot and is the handbrake in a vehicle; Space takes cover and opens the radio.
        self.assertEqual(does(self.text(m), "Q", "foot"), "a")
        self.assertEqual(does(self.text(m), "Q", "vehicle"), "a")
        self.assertEqual(does(self.text(m), "Space", "foot"), "rb")
        self.assertEqual(does(self.text(m), "Space", "vehicle"), "dpad_left")
        self.assertEqual(does(self.text(m), "W", "foot"), "ls_up")
        result = controls.diff({}, m, self.L)
        self.assertEqual([c["key"] for c in result["changes"]], ["Q", "Space"])
        self.assertEqual(result["lost"], [])

    def test_a_move_to_a_free_key(self):
        m = controls.rebind({}, self.L, "Space", "G")
        self.assertEqual(self.text(m), "G:Space,Space:None")
        self.check_brief_rule(m)
        self.assertEqual(does(self.text(m), "G", "foot"), "a")
        self.assertIsNone(does(self.text(m), "Space", "foot"))
        # A mouse button is a key like the others.
        m = controls.rebind({}, self.L, "Tab", "Mouse4")
        self.assertEqual(self.text(m), "Tab:None,Mouse4:Tab")
        self.assertEqual(does(self.text(m), "Mouse4", "vehicle"), "lb")

    def test_a_move_onto_a_key_another_action_left(self):
        m = controls.rebind({}, self.L, "Space", "G")
        m = controls.rebind(m, self.L, "P", "Space")
        self.assertEqual(self.text(m), "G:Space,P:None,Space:P")
        self.check_brief_rule(m)
        self.assertEqual(does(self.text(m), "Space", "foot"), "menu")
        self.assertEqual(does(self.text(m), "G", "vehicle"), "a")
        self.assertIsNone(does(self.text(m), "P", "foot"))

    def test_moving_a_moved_action_again_and_onto_a_moved_one(self):
        m = controls.rebind({}, self.L, "Space", "G")
        m = controls.rebind(m, self.L, "Space", "T")     # G is let go: it is no key of the tables
        self.assertEqual(self.text(m), "T:Space,Space:None")
        m = controls.rebind(m, self.L, "E", "T")         # T stood for Space: the swap gives Space's action E
        self.assertEqual(self.text(m), "E:Space,T:E,Space:None")
        self.check_brief_rule(m)
        self.assertEqual(does(self.text(m), "E", "foot"), "a")
        self.assertEqual(does(self.text(m), "T", "vehicle"), "ls_click")

    def test_resets(self):
        swap = controls.rebind({}, self.L, "Space", "Q")
        self.assertEqual(controls.reset_action(swap, self.L, "Space"), {})
        self.assertEqual(controls.reset_action(swap, self.L, "Q"), {})
        onto = controls.rebind(controls.rebind({}, self.L, "Space", "G"), self.L, "P", "Space")
        back = controls.reset_action(onto, self.L, "Space")
        # Space is jump again; pause, which had taken Space, moves to the key jump left.
        self.assertEqual(self.text(back), "G:P,P:None")
        self.assertEqual(controls.reset_action(back, self.L, "P"), {})
        extra = controls.rebind({}, self.L, "Tab", "Mouse4", also=True)
        self.assertEqual(controls.reset_action(extra, self.L, "Tab"), {})
        self.assertEqual(controls.reset_action({}, self.L, "W"), {})

    def test_another_key_beside_and_a_key_made_nothing(self):
        m = controls.rebind({}, self.L, "Tab", "Mouse4", also=True)
        self.assertEqual(self.text(m), "Mouse4:Tab")
        self.assertEqual(controls.keys_for(m, "Tab"), ["Tab", "Mouse4"])
        # A second key that another action had: that action loses it.
        m = controls.rebind({}, self.L, "Space", "Q", also=True)
        self.assertEqual(self.text(m), "Q:Space")
        self.assertIn({"action": "Q", "text": controls.both_meanings(self.L, "Q")},
                      controls.diff({}, m, self.L)["lost"])
        # Unbind all keys of an action, or one of them.
        self.assertEqual(self.text(controls.unbind({}, self.L, "P")), "P:None")
        two = controls.rebind({}, self.L, "Space", "X", also=True)
        self.assertEqual(self.text(controls.unbind(two, self.L, "Space", "X")), "X:None")
        self.assertEqual(self.text(controls.unbind(controls.rebind({}, self.L, "Space", "G"), self.L, "Space")), "Space:None")

    def test_rebinding_to_the_same_key_changes_nothing(self):
        self.assertEqual(controls.rebind({}, self.L, "W", "W"), {})
        m = controls.rebind({}, self.L, "W", "Up")
        self.assertEqual(controls.rebind(m, self.L, "W", "Up"), m)

    def test_random_rebinds_keep_one_meaning_per_key_and_the_brief_rule(self):
        import random
        rng = random.Random(7)
        actions = controls.table_keys(self.L)
        keys = list(controls.KEY_NAMES)
        mapping = {}
        for _ in range(400):
            action, key = rng.choice(actions), rng.choice(keys)
            mapping = controls.rebind(mapping, self.L, action, key, also=rng.random() < 0.15)
            if rng.random() < 0.05:
                mapping = controls.reset_action(mapping, self.L, rng.choice(actions))
            text = self.text(mapping)
            remap, unread = runtime_remap(text)
            self.assertEqual(unread, [])
            self.assertEqual(controls.normalised(remap), mapping)
            self.assertEqual(controls.parse_text(text), mapping)
            self.assertNotIn(";", text)

    def test_the_layout_of_the_rows(self):
        rows = {row["key"]: row for row in controls.layout_rows(self.L)}
        self.assertEqual(rows["W"]["foot"]["does"], 'Walk forward')
        self.assertEqual(rows["W"]["vehicle"]["does"], 'Throttle')
        self.assertIsNone(rows["X"]["foot"])
        # In a vehicle X, H and Backspace are all the pad's B.
        self.assertEqual(rows["X"]["vehicle"]["same_as"], ["Back", "H"])
        self.assertIsNone(rows["Mouse2"]["vehicle"])
        self.assertEqual(set(rows), set(controls.table_keys(self.L)))
        classic = {row["key"]: row for row in controls.layout_rows("classic")}
        self.assertEqual(classic["V"]["foot"]["does"], 'Shoot')
        self.assertEqual(classic["V"]["vehicle"]["does"], 'Throttle')


class Flags(unittest.TestCase):
    def test_what_a_list_is_flagged_for(self):
        m = controls.parse_text("E:F,F:E,G:V,Mouse4:Tab,P:None")
        a = controls.analyse(m, "gta")
        self.assertEqual(a["swaps"], [["E", "F"]])
        self.assertEqual(a["shared"], [{"action": "Tab", "keys": ["Tab", "Mouse4"]}])
        self.assertEqual(a["unbound"], ["P"])
        self.assertEqual(a["idle"], [{"key": "G", "to": "V"}])
        self.assertTrue(any("G" in w and 'nothing' in w for w in a["warnings"]))
        self.assertTrue(any('Pause' in w for w in a["warnings"]))
        # In the classic table V is the right trigger: not idle there, and the layout is named.
        c = controls.analyse(m, "classic")
        self.assertEqual(c["idle"], [])
        self.assertTrue(any("classic layout" in w for w in c["warnings"]))
        self.assertEqual(controls.analyse({}, "gta")["warnings"], [])

    def test_key_warnings(self):
        self.assertTrue(any("Alt+Tab" in w for w in controls.key_warnings("Tab")))
        self.assertTrue(any("Alt" in w for w in controls.key_warnings("LAlt")))
        self.assertTrue(any("Caps Lock" in w for w in controls.key_warnings("Caps")))
        self.assertTrue(any("settings menu" in w for w in controls.key_warnings("F1")))
        self.assertTrue(any("Num Lock" in w for w in controls.key_warnings("Num4")))
        self.assertEqual(controls.key_warnings("G"), [])

    def test_lists_that_do_not_read_are_refused(self):
        for text in ["Shift:W", "W", "G:Nothing", ":", "H:", "Q:R,q:T"]:
            with self.assertRaises(ApiError, msg=text) as caught:
                controls.parse_text(text)
            self.assertEqual(caught.exception.status, 400)
        with self.assertRaises(ApiError):
            controls.parse_pairs([{"from": "Q", "to": "R"}, {"from": "q", "to": "T"}])
        with self.assertRaises(ApiError):
            controls.parse_pairs("Q:R")
        with self.assertRaises(ApiError):
            controls.parse_pairs([{"from": "A", "to": "B"}] * (controls.MAX_PAIRS + 1))
        # Read back leniently (a stored file): the last word on a key wins, as in kbm.rs; the rest is left out.
        self.assertEqual(controls.parse_pairs([{"from": "Q", "to": "R"}, {"from": "Q", "to": "T"},
                                               {"from": "Shift", "to": "W"}, "x"], strict=False), {"Q": "T"})
        self.assertEqual(controls.parse_text(" x:space, space:none; e=F ,W:W"), {"E": "F", "X": "Space",
                                                                                 "Space": None})


# ---------------------------------------------------------------- options and the variables

class Options(unittest.TestCase):
    def defaults(self):
        return controls.normalise({})

    def test_nothing_is_passed_while_everything_is_the_default(self):
        self.assertEqual(controls.env_of(self.defaults()), {})
        # A value equal to the default after rounding is not passed either.
        self.assertEqual(controls.env_of(controls.normalise({"mouse_curve": 0.6000001})), {})

    def test_each_option_becomes_its_variable(self):
        s = self.defaults()
        s.update(mouse_sensitivity=1.5, mouse_invert_y=True, mouse_curve=0.3, mouse_deadzone=0.0, mouse_look=False,
                 kbm_layout="classic", kbm_drive="off", kbm_settle_ms=250, prompts="playstation",
                 prompts_live=False, one_pad=False, remap=controls.rebind({}, "gta", "Space", "Q"))
        self.assertEqual(controls.env_of(s), {
            "LEONIDA_MOUSE_SENSITIVITY": "1.5", "LEONIDA_MOUSE_INVERT_Y": "1", "LEONIDA_MOUSE_CURVE": "0.3",
            "LEONIDA_MOUSE_DEADZONE": "0", "LEONIDA_MOUSE_LOOK": "0", "LEONIDA_KBM": "classic",
            "LEONIDA_KBM_DRIVE": "off", "LEONIDA_KBM_SETTLE_MS": "250", "LEONIDA_PROMPTS": "playstation",
            "LEONIDA_PROMPTS_LIVE": "0", "LEONIDA_ONE_PAD": "0", "LEONIDA_KBM_REMAP": "Q:Space,Space:Q"})
        # The variables the runtime reads by these names (gameinput.rs, kbm.rs, family.rs, glyphs.rs).
        if os.path.isdir(os.path.dirname(GAMEINPUT)):
            sources = ""
            for folder, _dirs, files in os.walk(os.path.dirname(GAMEINPUT)):
                for name in files:
                    if name.endswith(".rs"):
                        with open(os.path.join(folder, name), encoding="utf-8") as f:
                            sources += f.read()
            for name in controls.env_of(s):
                self.assertIn(f'"{name}"', sources, name)

    def test_the_words_fit_more_text(self):
        s = self.defaults()
        s.update(mouse_sensitivity=0.25, remap=controls.parse_text("X:Space,Space:None,Mouse4:Tab"))
        words = [f"{n}={v}" for n, v in sorted(controls.env_of(s).items())]
        for word in words:
            self.assertRegex(word, r"^LEONIDA_[A-Z0-9_]+=[^;]*$")
        self.assertEqual(words, ["LEONIDA_KBM_REMAP=X:Space,Space:None,Mouse4:Tab",
                                 "LEONIDA_MOUSE_SENSITIVITY=0.25"])

    def test_ranges_are_checked(self):
        good = [("mouse_sensitivity", 0.1), ("mouse_sensitivity", 10), ("mouse_sensitivity", "2,5"),
                ("mouse_curve", 0.2), ("mouse_curve", 2.0), ("mouse_deadzone", 0), ("mouse_deadzone", 0.9),
                ("kbm_settle_ms", 0), ("kbm_settle_ms", 3000), ("kbm_settle_ms", 400.0), ("mouse_look", False),
                ("kbm_layout", "classic"), ("kbm_drive", "on"), ("prompts", "xbox")]
        for name, value in good:
            controls.parse_option(name, value)
        self.assertEqual(controls.parse_option("mouse_sensitivity", "2,5"), 2.5)
        self.assertEqual(controls.parse_option("mouse_deadzone", 0.123456), 0.12)
        bad = [("mouse_sensitivity", 0.05), ("mouse_sensitivity", 10.5), ("mouse_sensitivity", "abc"),
               ("mouse_sensitivity", float("nan")), ("mouse_sensitivity", float("inf")), ("mouse_sensitivity", True),
               ("mouse_curve", 0.1), ("mouse_curve", 2.1), ("mouse_deadzone", -0.1), ("mouse_deadzone", 0.95),
               ("kbm_settle_ms", -1), ("kbm_settle_ms", 3001), ("kbm_settle_ms", 10.5), ("mouse_look", "yes"),
               ("mouse_invert_y", 1), ("kbm_layout", "gta5"), ("kbm_drive", "1"), ("prompts", "nintendo"),
               ("no_such_option", 1)]
        for name, value in bad:
            with self.assertRaises(ApiError, msg=f"{name}={value!r}") as caught:
                controls.parse_option(name, value)
            self.assertEqual(caught.exception.status, 400)
            self.assertTrue(re.search("[A-Za-z]{3}", caught.exception.message))

    def test_a_stored_file_is_read_leniently(self):
        s = controls.normalise({"mouse_sensitivity": 50, "mouse_curve": "x", "kbm_layout": "nope", "mouse_look": 0,
                                "remap": [{"from": "Q", "to": "Space"}, {"from": "??", "to": "W"}]})
        self.assertEqual(s["mouse_sensitivity"], 10.0)
        self.assertEqual(s["mouse_curve"], 0.6)
        self.assertEqual(s["kbm_layout"], "gta")
        self.assertIs(s["mouse_look"], True)
        self.assertEqual(s["remap"], {"Q": "Space"})
        self.assertEqual(controls.normalise(None), controls.normalise({}))


# ---------------------------------------------------------------- the routes

class Routes(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac_controls_")
        self.ctx = common.Context(settings_dir=self.tmp, can_run=False)
        self.ctx.modules["controls"] = controls
        self.routes = controls.routes(self.ctx)

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def call(self, method, action, body=None):
        return self.routes[(method, f"/api/controls/{action}")](body or {})

    def stored(self):
        path = os.path.join(self.tmp, "controls.json")
        if not os.path.exists(path):
            return None
        with open(path, "rb") as f:
            raw = f.read()
        self.assertNotIn(b"\r", raw)
        return json.loads(raw.decode("utf-8"))

    def test_the_routes_named_in_the_brief(self):
        for route in [("GET", "schema"), ("GET", "state"), ("POST", "option"), ("POST", "bind"),
                      ("POST", "unbind"), ("POST", "reset"), ("GET", "devices"), ("POST", "remap"),
                      ("GET", "glyphs")]:
            self.assertIn((route[0], f"/api/controls/{route[1]}"), self.routes)
        for (method, path) in self.routes:
            self.assertRegex(path, r"^/api/controls/[a-z0-9][a-z0-9_/-]*$")
            self.assertIn(method, ("GET", "POST"))

    def test_the_first_state_is_the_runtimes_defaults(self):
        state = self.call("GET", "state")
        self.assertEqual(state["options"], state["defaults"])
        self.assertEqual(state["changed"], [])
        self.assertEqual(state["more_text"], [])
        self.assertEqual(state["remap"]["pairs"], [])
        self.assertEqual(state["bindings"]["W"], ["W"])
        self.assertEqual(state["wired"]["known"], False)
        self.assertIsNone(self.stored())
        self.assertEqual(controls.more_text(self.ctx), [])
        self.assertEqual(controls.state(self.ctx), {"changed": 0, "layout": "gta", "remap_pairs": 0, "more_text": []})
        json.loads(common.to_json(state))

    def test_options_round_trip(self):
        state = self.call("POST", "option", {"name": "mouse_sensitivity", "value": 1.5})
        self.assertEqual(state["options"]["mouse_sensitivity"], 1.5)
        self.call("POST", "option", {"values": {"mouse_invert_y": True, "prompts": "keyboard"}})
        self.assertEqual(self.stored()["mouse_sensitivity"], 1.5)
        # Another launcher reading the same folder sees the same.
        other = controls.full_state(common.Context(settings_dir=self.tmp, can_run=False))
        self.assertEqual(other["options"]["prompts"], "keyboard")
        self.assertEqual(controls.more_text(self.ctx), ["LEONIDA_MOUSE_INVERT_Y=1", "LEONIDA_MOUSE_SENSITIVITY=1.5",
                                                        "LEONIDA_PROMPTS=keyboard"])
        with self.assertRaises(ApiError):
            self.call("POST", "option", {"name": "mouse_curve", "value": 5})
        with self.assertRaises(ApiError):
            self.call("POST", "option", {"values": {"mouse_curve": 1, "mouse_deadzone": 2}})
        self.assertEqual(self.stored()["mouse_curve"], 0.6)       # nothing of a refused request is kept
        self.call("POST", "reset", {"what": "option", "name": "mouse_sensitivity"})
        self.assertEqual(self.stored()["mouse_sensitivity"], 1.0)
        self.call("POST", "reset", {"what": "mouse"})
        self.assertFalse(self.stored()["mouse_invert_y"])
        self.assertEqual(self.stored()["prompts"], "keyboard")

    def test_bind_with_a_dry_run_first(self):
        check = self.call("POST", "bind", {"action": "Space", "context": "foot", "key": "q", "dry_run": True})
        self.assertTrue(check["preview"])
        self.assertEqual(check["result"]["text"], "Q:Space,Space:Q")
        self.assertEqual(len(check["result"]["changes"]), 2)
        self.assertIsNone(self.stored())
        state = self.call("POST", "bind", {"action": "Space", "context": "vehicle", "key": "Q"})
        self.assertTrue(state["result"]["saved"])
        self.assertEqual(self.stored()["remap"], [{"from": "Q", "to": "Space"}, {"from": "Space", "to": "Q"}])
        self.assertEqual(state["bindings"]["Space"], ["Q"])
        self.assertEqual(state["remap"]["swaps"], [["Q", "Space"]])
        self.assertIn("LEONIDA_KBM_REMAP=Q:Space,Space:Q", state["more_text"])
        state = self.call("POST", "reset", {"what": "action", "action": "Space"})
        self.assertEqual(state["remap"]["pairs"], [])
        self.assertEqual(self.stored()["remap"], [])

    def test_bind_is_checked(self):
        for body in [{"action": "X", "context": "foot", "key": "G"},       # X does nothing on foot
                     {"action": "Mouse2", "context": "vehicle", "key": "G"},
                     {"action": "V", "context": "foot", "key": "G"},       # not an action of the GTA V tables
                     {"action": "Space", "context": "foot", "key": "Shift"},
                     {"action": "Space", "context": "sideways", "key": "G"},
                     {"action": "Space", "context": "foot"}]:
            with self.assertRaises(ApiError, msg=body) as caught:
                self.call("POST", "bind", body)
            self.assertEqual(caught.exception.status, 400)
        self.assertIsNone(self.stored())
        # With the classic table V is an action, the same pair for both contexts.
        self.call("POST", "option", {"name": "kbm_layout", "value": "classic"})
        state = self.call("POST", "bind", {"action": "V", "context": "vehicle", "key": "G"})
        self.assertEqual(state["remap"]["text"], "G:V,V:None")

    def test_unbind_remap_and_resets(self):
        state = self.call("POST", "unbind", {"action": "P"})
        self.assertEqual(state["remap"]["unbound"], ["P"])
        with self.assertRaises(ApiError):
            self.call("POST", "remap", {"pairs": [{"from": "E", "to": "F"}, {"from": "e", "to": "Q"}]})
        check = self.call("POST", "remap", {"text": "E:F,F:E", "dry_run": True})
        self.assertEqual([c["key"] for c in check["result"]["changes"]], ["E", "F", "P"])
        self.assertEqual(self.stored()["remap"], [{"from": "P", "to": "None"}])
        state = self.call("POST", "remap", {"pairs": [{"from": "E", "to": "F"}, {"from": "F", "to": "E"}]})
        self.assertEqual(state["remap"]["text"], "E:F,F:E")
        self.call("POST", "option", {"name": "kbm_drive", "value": "on"})
        self.call("POST", "option", {"name": "mouse_look", "value": False})
        # A reset of the whole key table, or of everything, is done only when the page says it asked first.
        for what in ("keyboard", "keys", "all"):
            with self.assertRaises(ApiError) as caught:
                self.call("POST", "reset", {"what": what})
            self.assertEqual(caught.exception.status, 400, what)
        self.assertEqual(self.stored()["remap"], [{"from": "E", "to": "F"}, {"from": "F", "to": "E"}])
        self.assertTrue(self.call("POST", "reset", {"what": "all", "dry_run": True})["preview"])
        state = self.call("POST", "reset", {"what": "keyboard", "confirm": True})
        self.assertEqual(state["remap"]["pairs"], [])
        self.assertEqual(state["options"]["kbm_drive"], "auto")
        self.assertFalse(state["options"]["mouse_look"])
        state = self.call("POST", "reset", {"what": "all", "confirm": True})
        self.assertEqual(state["options"], state["defaults"])
        self.assertEqual(state["more_text"], [])

    def test_a_broken_file_gives_the_defaults(self):
        with open(os.path.join(self.tmp, "controls.json"), "w", encoding="utf-8", newline="\n") as f:
            f.write("{ not json")
        self.assertEqual(self.call("GET", "state")["more_text"], [])
        self.assertTrue(os.path.exists(os.path.join(self.tmp, "controls.json.corrupt")))

    def test_whether_the_start_command_carries_them(self):
        class Config:
            carries = True

            @staticmethod
            def play_command(ctx, prepare_only=False):
                words = ctx.module("controls").more_text(ctx) if Config.carries else []
                return ["powershell", "-File", "play-d3d12.ps1", "-SeriesS", "-MoreText",
                        ";".join(["LEONIDA_OTHER=1", *words])]
        self.ctx.modules["config"] = Config
        self.call("POST", "option", {"name": "mouse_curve", "value": 0.8})
        self.assertEqual(self.call("GET", "state")["wired"], {"known": True, "ok": True, "missing": [],
                                                               "reason": None})
        Config.carries = False
        wired = self.call("GET", "state")["wired"]
        self.assertEqual((wired["ok"], wired["missing"]), (False, ["LEONIDA_MOUSE_CURVE=0.8"]))

        class Broken:
            @staticmethod
            def play_command(ctx, prepare_only=False):
                raise ApiError("Не задана папка игры.", status=409)
        self.ctx.modules["config"] = Broken
        wired = self.call("GET", "state")["wired"]
        self.assertEqual((wired["known"], wired["reason"]), (False, "Не задана папка игры."))

    def test_gamepads_and_glyph_movies(self):
        found = self.call("GET", "devices")
        if os.name == "nt" and found["available"]:
            self.assertEqual([s["slot"] for s in found["slots"]], [1, 2, 3, 4])
            for slot in found["slots"]:
                self.assertEqual(set(slot), {"slot", "connected"})
                self.assertIsInstance(slot["connected"], bool)
        else:
            self.assertEqual(found["slots"], [])
            self.assertTrue(found["reason"])
        self.assertIn("Sony", found["sony"])
        movies = self.call("GET", "glyphs")
        self.assertEqual([b["build"] for b in movies["builds"]], ["play", "diag"])
        for build in movies["builds"]:
            for movie in build["movies"]:
                self.assertTrue(movie["found"] is None or movie["found"].endswith(movie["file"]))


@unittest.skipUnless(POWERSHELL and os.name == "nt" and os.path.isfile(PLAY), "needs Windows PowerShell")
class TheStartScriptTakesTheWords(unittest.TestCase):
    """scripts/play-d3d12.ps1 -DryRun on an empty stand-in for the game's executable: what more_text gives passes
    the script's -MoreText check and reaches the runtime's settings unchanged."""

    def test_more_text_reaches_the_settings(self):
        s = controls.normalise({})
        s.update(mouse_sensitivity=1.25, prompts="keyboard",
                 remap=controls.rebind(controls.rebind({}, "gta", "Space", "Q"), "gta", "Tab", "Mouse4"))
        words = [f"{n}={v}" for n, v in sorted(controls.env_of(s).items())]
        with tempfile.TemporaryDirectory() as tmp:
            game = os.path.join(tmp, "game")
            os.mkdir(game)
            open(os.path.join(game, "game_scarlett_master.exe"), "wb").close()
            env = {k: v for k, v in os.environ.items() if not k.upper().startswith("LEONIDA_")}
            done = subprocess.run([POWERSHELL, "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File",
                                   PLAY, "-Game", game, "-Data", os.path.join(tmp, "data"), "-SeriesS", "-Dlss",
                                   "quality", "-SkipMemoryCheck", "-DryRun", "-MoreText", ";".join(words)],
                                  env=env, capture_output=True, encoding="utf-8", errors="replace", timeout=180)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        settings = dict(line.split("=", 1) for line in done.stdout.splitlines()
                        if line.startswith("LEONIDA_") and "=" in line)
        for word in words:
            name, value = word.split("=", 1)
            self.assertEqual(settings.get(name), value, done.stdout)


if __name__ == "__main__":
    unittest.main(verbosity=2)
