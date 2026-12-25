#!/usr/bin/env python3
"""The Cognac Launcher's preferences, folders and About information (launcher/cognac/backend/appearance.py).

    python -I tests/test_cognac_appearance.py

Everything runs with a settings folder of its own in the temp folder and can_run False: no dialog opens, nothing is
started, nothing of the user's own settings, saves or mods is read or written, nothing goes to the internet. The test
pictures are a few dozen bytes each (the 40 MB limit is tested by lowering it).

Covered: the preferences are checked and round-trip; state() gives the shell's shape; a picture is accepted by its
first bytes (PNG, JPEG, WebP) and refused otherwise or when too big, and is served under /media only while it stays
usable; the folders are checked on temp folders and kept in the core's launcher.json; the dialogs are refused in
preview; the About data has the licence, the credits and the unofficial statement and no absolute path; the end of a
long shader compile is told once; the routes answer over HTTP with the token, and the picture with the cookie.
"""
from __future__ import annotations

import http.client
import importlib.util
import json
import glob
import os
import re
import shutil
import sys
import tempfile
import threading
import time
import unittest

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
COGNAC = os.path.join(REPO, "launcher", "cognac")
BACKEND = os.path.join(COGNAC, "backend")


def _load(name: str, path: str):
    module = sys.modules.get(name)
    if module is not None:
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


server = _load("cognac_server_under_test", os.path.join(COGNAC, "server.py"))
common = sys.modules["cognac_common"]
appearance = _load("cognac_appearance", os.path.join(BACKEND, "appearance.py"))
ApiError = common.ApiError

PNG = b"\x89PNG\r\n\x1a\n" + b"\x00" * 24
JPEG = b"\xff\xd8\xff\xe0" + b"\x00" * 24
WEBP = b"RIFF\x18\x00\x00\x00WEBPVP8 " + b"\x00" * 12
GIF = b"GIF89a" + b"\x00" * 24


def write_bytes(path: str, data: bytes) -> str:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)
    return path


class Isolated(unittest.TestCase):
    """A Context with a temp settings folder (and data and mods folders inside it), in preview mode."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac-appearance-")
        self.ctx = common.Context(settings_dir=os.path.join(self.tmp, "settings"), can_run=False)
        self.events = self.ctx.bus.subscribe()

    def tearDown(self):
        self.ctx.bus.unsubscribe(self.events)
        shutil.rmtree(self.tmp, ignore_errors=True)

    def topics(self) -> list[str]:
        found = []
        while True:
            event = self.events.get(timeout=0)
            if event is None:
                return found
            found.append(event[1])


class PrefsTest(Isolated):
    def test_defaults_and_normalise(self):
        self.assertEqual(appearance.load(self.ctx), appearance.DEFAULTS)
        kept = appearance.normalise({"accent": "teal", "motion": "maybe", "ui_scale": 1.33, "background": "nope",
                                     "compact": "yes", "notify_shaders": 1})
        self.assertEqual(kept, appearance.DEFAULTS)
        kept = appearance.normalise({"accent": "gold", "motion": False, "ui_scale": 1.25, "background": "dusk",
                                     "compact": True, "notify_shaders": False})
        self.assertEqual((kept["accent"], kept["motion"], kept["ui_scale"], kept["background"], kept["compact"],
                          kept["notify_shaders"]), ("gold", "off", 1.25, "dusk", True, False))
        # A picture background with no picture falls back to the default.
        self.assertEqual(appearance.normalise({"background": "picture"})["background"], "banner")
        self.assertEqual(appearance.normalise(None), appearance.DEFAULTS)
        self.assertEqual(appearance.normalise(["violet"]), appearance.DEFAULTS)

    def test_set_round_trip(self):
        answer = appearance.set_prefs(self.ctx, {"accent": "pink", "motion": "off", "ui_scale": 1.1,
                                                 "background": "plain", "notify_shaders": False})
        self.assertEqual(answer["prefs"]["accent"], "pink")
        prefs = appearance.load(self.ctx)
        self.assertEqual((prefs["accent"], prefs["motion"], prefs["ui_scale"], prefs["background"],
                          prefs["notify_shaders"]), ("pink", "off", 1.1, "plain", False))
        with open(os.path.join(self.ctx.settings_dir, "appearance.json"), encoding="utf-8") as f:
            self.assertEqual(json.load(f)["accent"], "pink")
        self.assertIn("changed", self.topics())
        appearance.set_prefs(self.ctx, {"motion": True})
        self.assertEqual(appearance.load(self.ctx)["motion"], "on")
        # Another key alone leaves the rest as it was.
        appearance.set_prefs(self.ctx, {"ui_scale": 0.9})
        self.assertEqual(appearance.load(self.ctx)["accent"], "pink")

    def test_bad_values_are_refused_and_nothing_is_saved(self):
        appearance.set_prefs(self.ctx, {"accent": "blue"})
        for body in ({"accent": "teal"}, {"motion": "maybe"}, {"ui_scale": 3}, {"ui_scale": 1.17},
                     {"background": "x"}, {"compact": "maybe"}, {}, {"accent": "red", "ui_scale": "big"}):
            with self.subTest(body=body), self.assertRaises(ApiError) as caught:
                appearance.set_prefs(self.ctx, body)
            self.assertEqual(caught.exception.status, 400)
        self.assertEqual(appearance.load(self.ctx)["accent"], "blue")
        with self.assertRaises(ApiError) as caught:
            appearance.set_prefs(self.ctx, {"background": "picture"})
        self.assertEqual(caught.exception.status, 409)

    def test_reset(self):
        appearance.set_prefs(self.ctx, {"accent": "red", "motion": "off"})
        answer = appearance.reset_prefs(self.ctx)
        self.assertEqual(appearance.load(self.ctx), appearance.DEFAULTS)
        self.assertEqual(answer["look"]["accent"], "cognac")

    def test_state_has_the_shells_shape(self):
        look = appearance.state(self.ctx)
        for key in ("accent", "motion", "background", "background_url", "ui_scale", "compact"):
            self.assertIn(key, look)
        self.assertIn(look["accent"], appearance.ACCENTS)
        self.assertIn(look["motion"], ("on", "off"))
        self.assertIn(look["background"], ("glow", "dusk", "plain", "image"))
        self.assertTrue(0.8 <= look["ui_scale"] <= 1.5)
        # The default is ART's banner, served from web/img.
        self.assertEqual((look["background"], look["background_url"]), ("image", "/img/banner.svg"))
        self.assertTrue(os.path.isfile(os.path.join(COGNAC, "web", "img", "banner.svg")))
        appearance.set_prefs(self.ctx, {"background": "dusk"})
        look = appearance.state(self.ctx)
        self.assertEqual((look["background"], look["background_url"]), ("dusk", None))
        # The shell takes a background_url only of this shape (app.js applyAppearance).
        appearance.set_prefs(self.ctx, {"background": "banner"})
        self.assertRegex(appearance.state(self.ctx)["background_url"], r"^/[A-Za-z0-9/_.?=&%-]*$")


class PictureTest(Isolated):
    def test_sniff(self):
        self.assertEqual(appearance.sniff(PNG[:12]), "image/png")
        self.assertEqual(appearance.sniff(JPEG[:12]), "image/jpeg")
        self.assertEqual(appearance.sniff(WEBP[:12]), "image/webp")
        self.assertIsNone(appearance.sniff(GIF[:12]))
        self.assertIsNone(appearance.sniff(b"RIFF\x00\x00\x00\x00WAVE"))
        self.assertIsNone(appearance.sniff(b""))

    def test_picture_type_by_bytes_and_name(self):
        folder = os.path.join(self.tmp, "pictures")
        self.assertEqual(appearance.picture_type(write_bytes(os.path.join(folder, "a.png"), PNG)), "image/png")
        self.assertEqual(appearance.picture_type(write_bytes(os.path.join(folder, "b.JPG"), JPEG)), "image/jpeg")
        self.assertEqual(appearance.picture_type(write_bytes(os.path.join(folder, "c.jpeg"), JPEG)), "image/jpeg")
        self.assertEqual(appearance.picture_type(write_bytes(os.path.join(folder, "d.webp"), WEBP)), "image/webp")
        # A picture's name on something else, another picture format, a picture under another name, an empty file,
        # a missing one: all refused.
        self.assertIsNone(appearance.picture_type(write_bytes(os.path.join(folder, "e.png"), b"<script>")))
        self.assertIsNone(appearance.picture_type(write_bytes(os.path.join(folder, "f.png"), GIF)))
        self.assertIsNone(appearance.picture_type(write_bytes(os.path.join(folder, "g.gif"), GIF)))
        self.assertIsNone(appearance.picture_type(write_bytes(os.path.join(folder, "h.txt"), PNG)))
        self.assertIsNone(appearance.picture_type(write_bytes(os.path.join(folder, "i.png"), b"")))
        self.assertIsNone(appearance.picture_type(os.path.join(folder, "missing.png")))
        self.assertIsNone(appearance.picture_type(""))

    def test_oversize_is_refused(self):
        path = write_bytes(os.path.join(self.tmp, "big.png"), PNG + b"\x00" * 100)
        saved = appearance.MAX_PICTURE
        try:
            appearance.MAX_PICTURE = 64
            kind, problem = appearance.picture_check(path)
            self.assertIsNone(kind)
            self.assertIn('MB', problem)
            with self.assertRaises(ApiError):
                appearance.set_picture(self.ctx, path)
        finally:
            appearance.MAX_PICTURE = saved
        self.assertEqual(appearance.MAX_PICTURE, 40 * 1024 * 1024)
        self.assertEqual(appearance.picture_type(path), "image/png")

    def test_a_chosen_picture_is_shown_and_served_while_it_lasts(self):
        path = write_bytes(os.path.join(self.tmp, "pictures", "dusk.webp"), WEBP)
        answer = appearance.set_picture(self.ctx, path)
        self.assertEqual(answer["prefs"]["background"], "picture")
        self.assertNotIn("picture", answer["prefs"], "the path stays on the server")
        self.assertEqual(answer["picture"]["name"], "dusk.webp")
        look = appearance.state(self.ctx)
        self.assertEqual(look["background"], "image")
        self.assertTrue(look["background_url"].startswith("/media/appearance/background?v="))
        self.assertRegex(look["background_url"], r"^/[A-Za-z0-9/_.?=&%-]*$")
        media = appearance.routes(self.ctx)[("GET", "/media/appearance/background")]
        served = media({})
        self.assertIsInstance(served, common.File)
        self.assertEqual((served.path, served.content_type), (os.path.abspath(path), "image/webp"))
        # The file is replaced by something that is not a picture: the glow shows and nothing is served.
        write_bytes(path, b"MZ\x90\x00" + b"\x00" * 20)
        look = appearance.state(self.ctx)
        self.assertEqual((look["background"], look["background_url"], look["background_choice"]),
                         ("glow", None, "picture"))
        with self.assertRaises(ApiError) as caught:
            media({})
        self.assertEqual(caught.exception.status, 404)
        info = appearance.prefs_answer(self.ctx)["picture"]
        self.assertFalse(info["ok"])
        self.assertTrue(info["problem"])

    def test_a_file_that_is_not_a_picture_is_refused(self):
        path = write_bytes(os.path.join(self.tmp, "fake.jpg"), b"not a picture at all")
        with self.assertRaises(ApiError):
            appearance.set_picture(self.ctx, path)
        self.assertEqual(appearance.load(self.ctx)["picture"], "")

    def test_forget(self):
        appearance.set_picture(self.ctx, write_bytes(os.path.join(self.tmp, "p.png"), PNG))
        answer = appearance.forget_picture(self.ctx)
        self.assertEqual(answer["prefs"]["background"], "banner")
        self.assertEqual(appearance.load(self.ctx)["picture"], "")
        with self.assertRaises(ApiError):
            appearance.routes(self.ctx)[("GET", "/media/appearance/background")]({})

    def test_the_dialog_is_refused_in_preview(self):
        handlers = appearance.routes(self.ctx)
        with self.assertRaises(ApiError) as caught:
            handlers[("POST", "/api/appearance/pick-picture")]({})
        self.assertEqual(caught.exception.status, 409)
        self.assertFalse(appearance.prefs_answer(self.ctx)["can_pick"])


class FoldersTest(Isolated):
    def test_the_game_folder_must_hold_the_executable(self):
        core = self.ctx.core
        empty = os.path.join(self.tmp, "empty")
        os.makedirs(empty)
        game = os.path.join(self.tmp, "game")
        write_bytes(os.path.join(game, core.EXPECTED_EXE), b"")
        self.assertTrue(appearance.game_dir_problem(core, ""))
        self.assertTrue(appearance.game_dir_problem(core, empty))
        self.assertTrue(appearance.game_dir_problem(core, os.path.join(self.tmp, "nowhere")))
        self.assertEqual(appearance.game_dir_problem(core, game), "")
        with self.assertRaises(ApiError):
            appearance.set_folder(self.ctx, "game_dir", empty)
        with self.assertRaises(ApiError):
            appearance.set_folder(self.ctx, "game_dir", "")
        self.assertEqual(self.ctx.settings()["game_dir"], "")
        info = appearance.set_folder(self.ctx, "game_dir", game)
        self.assertEqual(self.ctx.settings()["game_dir"], os.path.normpath(game))
        self.assertTrue(info["game_dir"]["ok"])
        self.assertIn("changed", self.topics())

    def test_data_and_mods_folders(self):
        data = os.path.join(self.tmp, "my-data")
        info = appearance.set_folder(self.ctx, "data_dir", data)
        self.assertTrue(os.path.isdir(data), "data_dir_problem makes the folder")
        self.assertEqual(info["data_dir"]["in_use"], os.path.normpath(data))
        self.assertFalse(info["data_dir"]["default"])
        self.assertEqual(self.ctx.settings()["data_dir"], os.path.normpath(data))
        info = appearance.set_folder(self.ctx, "data_dir", "")
        self.assertTrue(info["data_dir"]["default"])
        self.assertEqual(self.ctx.settings()["data_dir"], "")
        with self.assertRaises(ApiError):
            appearance.set_folder(self.ctx, "mods_dir", os.path.join(self.tmp, "no-mods-here"))
        mods = os.path.join(self.tmp, "mods2")
        write_bytes(os.path.join(mods, "one", "mod.json"), b"{}")
        os.makedirs(os.path.join(mods, "not-a-mod"))
        info = appearance.set_folder(self.ctx, "mods_dir", mods)
        self.assertEqual(info["mods_dir"]["mods"], 1)
        self.assertEqual(self.ctx.settings()["mods_dir"], os.path.normpath(mods))
        with self.assertRaises(ApiError):
            appearance.set_folder(self.ctx, "background", mods)

    def test_a_data_folder_that_cannot_be_made_is_refused(self):
        blocker = write_bytes(os.path.join(self.tmp, "a-file"), b"x")
        with self.assertRaises(ApiError):
            appearance.set_folder(self.ctx, "data_dir", os.path.join(blocker, "data"))

    def test_folders_shape_and_the_other_keys_are_kept(self):
        self.ctx.update_settings(dlss_mode="quality")
        appearance.set_folder(self.ctx, "data_dir", os.path.join(self.tmp, "d"))
        self.assertEqual(self.ctx.settings()["dlss_mode"], "quality")
        info = appearance.folders(self.ctx)
        for key in ("game_dir", "data_dir", "mods_dir", "settings_dir", "can_pick", "game_running"):
            self.assertIn(key, info)
        self.assertFalse(info["can_pick"])
        self.assertEqual(info["settings_dir"], self.ctx.settings_dir)
        json.dumps(info)

    def test_dialogs_are_refused_in_preview_and_names_are_checked(self):
        handlers = appearance.routes(self.ctx)
        with self.assertRaises(ApiError) as caught:
            handlers[("POST", "/api/appearance/pick-folder")]({"what": "game_dir"})
        self.assertEqual(caught.exception.status, 409)
        for body in ({"what": "C:\\Windows"}, {"what": "../x"}, {}):
            with self.subTest(body=body), self.assertRaises(ApiError):
                handlers[("POST", "/api/appearance/pick-folder")](body)
        with self.assertRaises(ApiError):
            handlers[("POST", "/api/appearance/reset-folder")]({"what": "game_dir"})
        # Opening a folder in preview says what it would open and opens nothing.
        answer = handlers[("POST", "/api/appearance/open-folder")]({"what": "settings"})
        self.assertEqual(answer, {"preview": True, "would_open": self.ctx.settings_dir})


class AboutTest(Isolated):
    @unittest.skipIf(not os.path.isfile(os.path.join(REPO, "d3d12", "README.md")), "the credits are read from the runtime README of the full Leonida Continued checkout")
    def test_licence_credits_and_statement(self):
        info = appearance.about(self.ctx)
        self.assertEqual(info["launcher"]["version"], "1.2.1")
        self.assertEqual(appearance.VERSION, "1.2.1")
        self.assertEqual(info["licence"]["id"], "GPL-3.0-or-later")
        self.assertIn("GNU General Public License", info["licence"]["notice"])
        self.assertTrue(info["licence"]["present"])
        self.assertIn("not affiliated with", info["unofficial"])
        self.assertTrue(any("signed updates" in line for line in info["what_it_is"]))
        text = " ".join(item["text"] for item in info["credits"])
        # The original Leonida project and its author, the runtime's direct origin, the VIctory tree, NVIDIA.
        for name in ("NotRexed", "trustno1-coder/VIctory-NVIDIA", "Marvisak", "avatarmanz/VIctory-7900XTX",
                     "fxceless/victory-fork", "DLSS"):
            self.assertIn(name, text)
        self.assertIn("NotRexed", info["credits"][0]["text"], "the project this one continues comes first")
        sources = {item["source"] for item in info["credits"]}
        self.assertEqual(sources, {"README.md", "d3d12/README.md", "tools/leonida_launcher.py"})
        # The About page covers signed releases, optional libraries and token-based browser mode.
        self.assertTrue(any("DLSS" in line and "Components" in line for line in info["what_it_is"]))
        self.assertTrue(any("token" in line for line in info["what_it_is"]))
        self.assertFalse(any("лишь окну" in line for line in info["what_it_is"]))
        for item in info["credits"]:
            for link in item["links"]:
                self.assertRegex(link["url"], r"^https?://")
        self.assertEqual(info["core"]["name"], "Leonida Continued (D3D12)")
        self.assertEqual({build["name"] for build in info["core"]["builds"]}, {"play", "diag"})

    def test_no_absolute_paths(self):
        info = appearance.about(self.ctx)
        text = json.dumps(info, ensure_ascii=False)
        home = os.path.expanduser("~")
        for needle in (home, REPO, self.tmp, home.replace("\\", "\\\\"), REPO.replace("\\", "\\\\")):
            self.assertNotIn(needle, text)

        def walk(value):
            if isinstance(value, dict):
                for item in value.values():
                    walk(item)
            elif isinstance(value, list):
                for item in value:
                    walk(item)
            elif isinstance(value, str):
                self.assertFalse(re.match(r"^[A-Za-z]:[\\/]", value), value)
                self.assertFalse(value.startswith(("/home/", "/Users/", "\\\\")), value)
                self.assertNotRegex(value, r"(?i)\\users\\")

        walk(info)

    def test_the_origins_have_words_without_the_readmes(self):
        nowhere = os.path.join(self.tmp, "nowhere")
        self.assertIn("NotRexed", appearance.leonida_credit(nowhere)["text"])
        self.assertIn("trustno1-coder/VIctory-NVIDIA", appearance.origin_credit(nowhere)["text"])
        folder = os.path.join(self.tmp, "repo2", "d3d12")
        os.makedirs(folder)
        with open(os.path.join(folder, "README.md"), "w", encoding="utf-8", newline="\n") as f:
            f.write("# R\n\nIntro. It grew from A, through trustno1-coder/VIctory-NVIDIA and others.\n\n## Credits\n")
        found = appearance.origin_credit(os.path.join(self.tmp, "repo2"))
        self.assertEqual(found["text"], "The Direct3D 12 runtime grew from A, through trustno1-coder/VIctory-NVIDIA "
                                        "and others.")

    def test_readme_credits_parser(self):
        folder = os.path.join(self.tmp, "repo", "d3d12")
        os.makedirs(folder)
        with open(os.path.join(folder, "README.md"), "w", encoding="utf-8", newline="\n") as f:
            f.write("# X\n\n## Credits\n\nIntro.\n\n- **[A/b](https://example.org/a)**: one\n  two.\n- C, `D`.\n\n"
                    "## License\n\n- not a credit\n")
        found = appearance.readme_credits(os.path.join(self.tmp, "repo"))
        self.assertEqual([item["text"] for item in found], ["A/b: one two.", "C, D."])
        self.assertEqual(found[0]["links"], [{"text": "A/b", "url": "https://example.org/a"}])
        self.assertEqual(appearance.readme_credits(os.path.join(self.tmp, "nowhere")), [])

    def test_licence_text(self):
        answer = appearance.licence_text(self.ctx)
        self.assertIn("GNU GENERAL PUBLIC LICENSE", answer["text"])
        self.assertEqual(answer["file"], "LICENSE")


def snapshot(started: float, stage: str, busy: bool = True, kind: str = "play", fine=None) -> dict:
    return {"started_at": started, "stage": stage, "busy": busy, "kind": kind, "fine": fine}


class FirstLanguage(Isolated):
    """The interface's language before one was ever chosen."""

    def language_after_start(self, windows: str | None, isolated: bool = False, env: dict | None = None) -> tuple:
        import unittest.mock
        self.ctx.isolated = isolated
        default, now = appearance.DEFAULTS["language"], common.language()
        with unittest.mock.patch.object(appearance, "windows_language", lambda: windows), \
                unittest.mock.patch.dict(os.environ, env or {}):
            if not env:
                os.environ.pop("COGNAC_LANG", None)
            try:
                common.set_language((env or {}).get("COGNAC_LANG") or "en")
                appearance.start(self.ctx)
                return common.language(), appearance.load(self.ctx)["language"]
            finally:
                appearance.stop(self.ctx)
                appearance.DEFAULTS["language"] = default
                common.set_language(now)

    def test_first_run_defaults_to_english(self):
        self.assertEqual(self.language_after_start("ru"), ("en", "en"), "the texts and what the settings show")
        self.assertEqual(self.language_after_start("en"), ("en", "en"))
        self.assertEqual(self.language_after_start(None), ("en", "en"), "a language the interface does not have")

    def test_desktop_language_respects_a_saved_choice(self):
        env = {"COGNAC_DESKTOP_LANGUAGE": "ru-RU"}
        self.assertEqual(self.language_after_start("ru", env=env), ("ru", "ru"))
        self.ctx.write_json(appearance.PREFS_FILE, {"language":"en"})
        self.assertEqual(self.language_after_start("ru", env=env), ("en", "en"))

    def test_a_choice_made_before_wins(self):
        self.ctx.write_json(appearance.PREFS_FILE, {"language": "en"})
        self.assertEqual(self.language_after_start("ru"), ("en", "en"))

    def test_tests_and_the_preview_do_not_follow_this_pc(self):
        self.assertEqual(self.language_after_start("ru", isolated=True), ("en", "en"))
        self.assertEqual(self.language_after_start("ru", env={"COGNAC_LANG": "en"})[0], "en")


class CompileWatchTest(unittest.TestCase):
    def test_a_long_compile_is_told_once(self):
        watch = appearance.CompileWatch(after_s=30)
        self.assertIsNone(watch.feed(None, 0))
        self.assertIsNone(watch.feed(snapshot(1, "check"), 0))
        self.assertIsNone(watch.feed(snapshot(1, "shaders"), 1))
        self.assertIsNone(watch.feed(snapshot(1, "pipelines"), 20))
        notice = watch.feed(snapshot(1, "start"), 95)
        self.assertIsNotNone(notice)
        self.assertEqual(notice["seconds"], 94)
        self.assertIn("1 min 34 s", notice["text"])
        self.assertIsNone(watch.feed(snapshot(1, "run"), 96))
        self.assertIsNone(watch.feed(snapshot(1, "run", busy=False, fine=True), 300))

    def test_a_short_compile_is_not_told(self):
        watch = appearance.CompileWatch(after_s=30)
        watch.feed(snapshot(2, "shaders"), 0)
        self.assertIsNone(watch.feed(snapshot(2, "start"), 5))
        self.assertIsNone(watch.feed(snapshot(2, "run"), 60))

    def test_prepare_only_and_a_new_run(self):
        watch = appearance.CompileWatch(after_s=30)
        watch.feed(snapshot(3, "pipelines", kind="prepare"), 0)
        self.assertIsNone(watch.feed(snapshot(3, "pipelines", kind="prepare"), 50))
        self.assertIsNone(watch.feed(snapshot(3, "pipelines", busy=False, kind="prepare", fine=False), 60))
        watch.feed(snapshot(4, "shaders", kind="prepare"), 100)
        notice = watch.feed(snapshot(4, "pipelines", busy=False, kind="prepare", fine=True), 200)
        self.assertEqual(notice["title"], 'Shaders prepared')
        # A start that ended in its compile says nothing here (the runner tells how it ended).
        watch.feed(snapshot(5, "shaders"), 300)
        self.assertIsNone(watch.feed(snapshot(5, "shaders", busy=False, fine=False), 400))


class WatcherThreadTest(Isolated):
    def test_the_watcher_tells_every_page(self):
        saved = appearance.NOTIFY_AFTER_S
        appearance.NOTIFY_AFTER_S = 0.5
        appearance.start(self.ctx)
        try:
            self.ctx.bus.publish("run", snapshot(7, "pipelines"))
            time.sleep(1.6)
            self.ctx.bus.publish("run", snapshot(7, "start"))
            deadline = time.monotonic() + 5
            seen: list = []
            while time.monotonic() < deadline and "appearance-notify" not in seen:
                event = self.events.get(timeout=0.5)
                if event is not None:
                    seen.append(event[1])
            self.assertIn("toast", seen)
            self.assertIn("appearance-notify", seen)
        finally:
            appearance.stop(self.ctx)
            appearance.NOTIFY_AFTER_S = saved


class HttpTest(unittest.TestCase):
    """The routes over HTTP, on a server that loads only this module."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="cognac-appearance-http-")
        cls.app = server.App(settings_dir=os.path.join(cls.tmp, "settings"), can_run=False, modules=("appearance",))
        cls.httpd = cls.app.serve(0)
        cls.thread = threading.Thread(target=cls.httpd.serve_forever, daemon=True)
        cls.thread.start()
        cls.app.start()

    @classmethod
    def tearDownClass(cls):
        cls.app.stop()
        cls.httpd.shutdown()
        cls.httpd.server_close()
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def request(self, method: str, path: str, body: dict | None = None, token: bool = True, cookie: bool = False):
        conn = http.client.HTTPConnection("127.0.0.1", self.app.port, timeout=10)
        try:
            headers = {"Host": f"127.0.0.1:{self.app.port}"}
            if token:
                headers["X-Cognac-Token"] = self.app.token
            if cookie:
                headers["Cookie"] = f"{self.app.cookie_name}={self.app.token}"
            data = None
            if method == "POST":
                data = json.dumps(body or {}).encode("utf-8")
                headers.update({"Content-Type": "application/json", "Content-Length": str(len(data))})
            conn.request(method, path, body=data, headers=headers)
            response = conn.getresponse()
            return response.status, {k.lower(): v for k, v in response.getheaders()}, response.read()
        finally:
            conn.close()

    def json(self, method: str, path: str, body: dict | None = None, token: bool = True):
        status, _headers, data = self.request(method, path, body, token)
        return status, json.loads(data.decode("utf-8"))

    def test_state_and_routes(self):
        status, answer = self.json("GET", "/api/state")
        self.assertEqual(status, 200)
        look = answer["data"]["appearance"]
        self.assertEqual(look["accent"], "cognac")
        self.assertEqual(answer["data"]["app"]["modules"], {"appearance": "ok"})
        for path in ("/api/appearance/prefs", "/api/appearance/folders", "/api/appearance/about",
                     "/api/appearance/licence"):
            with self.subTest(path=path):
                status, answer = self.json("GET", path)
                self.assertEqual(status, 200)
                self.assertTrue(answer["ok"])
        status, answer = self.json("POST", "/api/appearance/set", {"accent": "cyan"})
        self.assertEqual((status, answer["data"]["look"]["accent"]), (200, "cyan"))
        status, answer = self.json("POST", "/api/appearance/set", {"accent": "teal"})
        self.assertEqual(status, 400)
        self.assertFalse(answer["ok"])
        self.assertTrue(answer["message"])
        status, answer = self.json("POST", "/api/appearance/pick-folder", {"what": "game_dir"})
        self.assertEqual(status, 409)
        status, _answer = self.json("GET", "/api/appearance/prefs", token=False)
        self.assertEqual(status, 403)
        status, _answer = self.json("POST", "/api/appearance/reset")
        self.assertEqual(status, 400, "a reset the page did not confirm is refused")
        status, _answer = self.json("POST", "/api/appearance/reset", {"confirm": True})
        self.assertEqual(status, 200)

    def test_the_picture_needs_the_cookie(self):
        path = write_bytes(os.path.join(self.tmp, "bg.png"), PNG)
        appearance.set_picture(self.app.ctx, path)
        try:
            status, _headers, _data = self.request("GET", "/media/appearance/background?v=1", token=True)
            self.assertEqual(status, 403)
            status, headers, data = self.request("GET", "/media/appearance/background?v=1", token=False, cookie=True)
            self.assertEqual(status, 200)
            self.assertEqual(headers["content-type"], "image/png")
            self.assertEqual(data, PNG)
            self.assertIn("sandbox", headers["content-security-policy"])
        finally:
            appearance.forget_picture(self.app.ctx)
        status, _headers, _data = self.request("GET", "/media/appearance/background", token=False, cookie=True)
        self.assertEqual(status, 404)


if __name__ == "__main__":
    unittest.main()
