#!/usr/bin/env python3
"""A Cognac runtime package through the launcher: its settings file, its optional switches, several packages side by
side, what is said before and after a start (launcher/cognac/backend/runtimes.py, the Cognac part).

    python -I tests/test_cognac_package.py

Every package is made up in a temp folder (launcher/cognac/tools/fixtures.py fake_package: PE headers in place of
Cognac.exe, which cannot run) and every PC is test data. Nothing is started.

Covered: the settings file is never replaced silently (a byte order mark is read over; a value the launcher does not
list and a key it does not know stay in the file; a file it cannot read is not written until the player resets it,
and then stays beside the new one); what cognac-features.json declares decides the switches a page offers, with the
reason for the rest (and cognac-runtime.json stays as the released launchers take it); Metro+ and its extras; the
card's rules; frame generation up to 6x with its generator; the forbidden pairings are refused with the reason; a
chosen upscaler whose library is missing or does not pass its check is said before a start, and a runtime folder
without the DLSS files at all; "Безопасный запуск" offered after a failed start with an experimental feature on;
two packages side by side (name, version, the experimental mark, one-click switch there and back, own data and
cache, switches following the active one); the start's command (always the profile mode; a label; a safe start); the
first page shows what that command gives the runtime (profile, sizes, upscaler, cap, console), never the settings or
the warnings of the script runtime.
"""
from __future__ import annotations

import importlib.util
import json
import os
import shutil
import sys
import tempfile
import time
import types
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
COGNAC = os.path.join(REPO, "launcher", "cognac")
BACKEND = os.path.join(COGNAC, "backend")


def load(name: str, path: str):
    module = sys.modules.get(name)
    if module is not None and os.path.normcase(getattr(module, "__file__", "") or "") == os.path.normcase(path):
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = load("cognac_common", os.path.join(BACKEND, "common.py"))
runtimes = load("cognac_runtimes", os.path.join(BACKEND, "runtimes.py"))
hardware = load("cognac_hardware", os.path.join(BACKEND, "hardware.py"))
components = load("cognac_components", os.path.join(BACKEND, "components.py"))
runner = load("cognac_runner", os.path.join(BACKEND, "runner.py"))
fixtures = load("cognac_fixtures", os.path.join(COGNAC, "tools", "fixtures.py"))
features = runtimes.features
core = common.load_core()
common.set_language("en")

OWNER = {"profile": "metro", "console": "series-s", "output": "2560x1440", "scale": "0.667", "mode": "borderless",
         "hdr": "0", "vsync": "0", "tearing": "1", "cap": "120", "pacing": "0", "upscaler": "dlss", "preset": "K",
         "sharp": "0.4", "fg": "off", "af": "16x", "controls": "mnk", "prompts": "auto", "triggers": "1", "mods": "1",
         "intro": "0", "mips": "2560", "warm": "1"}
SHIPPED = features.read_features(fixtures.PACKAGE)["features"]
# A runtime from before the rows of 1.5: what it declares of them is nothing.
EARLIER = ["fg-2x", "fg-3x", "fg-4x", "fg-5x", "fg-6x", "fg-dlss", "fg-mvfg", "mfg-unlocker", "reflex", "weather-fix"]
EVERY = sorted(features.FEATURES)
LIBRARIES = ("dlss\\nvngx_dlss.dll", "fsr\\amd_fidelityfx_loader_dx12.dll")


class Case(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac package Тест ")
        self.game = fixtures.fake_game(os.path.join(self.tmp, "Игра"))
        self.count = 0
        hardware._log_cache.clear()

    def tearDown(self):
        for _ in range(40):
            shutil.rmtree(self.tmp, ignore_errors=True)
            if not os.path.exists(self.tmp):
                break
            time.sleep(0.05)

    def package(self, name: str | None = None, settings=OWNER, declared=SHIPPED, files=LIBRARIES, **kw) -> str:
        self.count += 1
        return fixtures.fake_package(os.path.join(self.tmp, name or f"Cognac {self.count}"), features=declared,
                                     settings=settings, files=files, **kw)

    def ctx_for(self, *roots: str, pc: str = "rtx3060", with_components: bool = False):
        """A launcher of its own settings folder with the packages remembered, the first one active."""
        ctx = common.Context(repo=os.path.join(self.tmp, "app"), settings_dir=os.path.join(self.tmp, f"settings {self.count}"),
                             can_run=False, core=core)
        os.makedirs(ctx.repo, exist_ok=True)
        ctx.update_settings(game_dir=self.game)
        ctx.modules.update(runtimes=runtimes, hardware=hardware)
        if with_components:
            ctx.modules["components"] = components
        ctx.hardware_fixture = fixtures.fixture(pc)
        for index, root in enumerate(roots):
            records = runtimes.identify(root)
            self.assertEqual(records[0]["status"], "supported", records[0].get("problems"))
            runtimes.remember(ctx, records, "test", activate=index == 0)
        return ctx

    def save(self, ctx, patch: dict) -> dict:
        return runtimes._ve_settings(ctx, patch, force=True)

    def raw(self, root: str) -> bytes:
        with open(os.path.join(root, "cognac-settings.json"), "rb") as f:
            return f.read()

    def on_disk(self, root: str) -> dict:
        return json.loads(self.raw(root).decode("utf-8-sig"))


class TheSettingsFileIsNeverReplacedSilently(Case):
    def test_a_byte_order_mark_is_read_over(self):
        text = b"\xef\xbb\xbf" + json.dumps(OWNER).encode("utf-8")
        root = self.package(settings=text)
        ctx = self.ctx_for(root)
        found = runtimes._ve_settings(ctx)
        self.assertEqual((found["values"]["output"], found["values"]["profile"], found["file"]["state"]),
                         ("2560x1440", "metro", "ok"))
        self.assertEqual(self.raw(root), text, "reading changes nothing")
        self.assertEqual(sorted(os.listdir(root)), sorted(set(os.listdir(root)) - {"cognac-settings.json.corrupt"}),
                         "the file is not put aside as .corrupt")
        self.assertEqual(runtimes.launch_plan(ctx)["expected"]["output"], "2560x1440")
        self.save(ctx, {"cap": "60"})
        self.assertEqual((self.on_disk(root)["output"], self.on_disk(root)["cap"]), ("2560x1440", "60"))
        # common.read_json_file, which every module's files go through, reads such a file too.
        path = os.path.join(self.tmp, "x.json")
        with open(path, "wb") as f:
            f.write(b"\xef\xbb\xbf{\"a\": 1}")
        self.assertEqual(common.read_json_file(path, {}), {"a": 1})
        self.assertFalse(os.path.exists(path + ".corrupt"))

    def test_values_out_of_the_list_and_unknown_keys_stay_until_the_player_changes_them(self):
        root = self.package(settings=dict(OWNER, scale="0.67", output="3440x1440", custom="mine", mips=3072))
        ctx = self.ctx_for(root)
        found = runtimes._ve_settings(ctx)
        self.assertEqual((found["values"]["scale"], found["values"]["output"]), ("0.667", "1920x1080"), "the page shows defaults")
        self.assertEqual({r["key"]: r["value"] for r in found["file"]["refused"]},
                         {"scale": "0.67", "output": "3440x1440", "mips": 3072})
        self.assertIn("scale=0.67", runtimes.preflight(ctx)[0]["text"])
        with self.assertRaises(common.ApiError) as stopped:
            runtimes.launch_plan(ctx)
        self.assertEqual((stopped.exception.status, stopped.exception.details["stage"]), (409, "runtime"))
        self.save(ctx, {"cap": "60"})
        disk = self.on_disk(root)
        self.assertEqual((disk["scale"], disk["output"], disk["mips"], disk["custom"], disk["cap"]),
                         ("0.67", "3440x1440", 3072, "mine", "60"), "another key's change does not touch them")
        self.save(ctx, {"scale": "0.667", "output": "2560x1440", "mips": "2560"})
        disk = self.on_disk(root)
        self.assertEqual((disk["scale"], disk["output"], disk["mips"], disk["custom"]), ("0.667", "2560x1440", "2560", "mine"))
        self.assertEqual(runtimes._ve_settings(ctx)["file"]["refused"], [])
        self.assertEqual(runtimes.preflight(ctx), [])

    def test_a_file_that_does_not_read_is_not_written_until_it_is_reset(self):
        root = self.package(settings=b"{ \"profile\": \"metro\", ")
        ctx = self.ctx_for(root)
        found = runtimes._ve_settings(ctx)
        self.assertEqual((found["file"]["state"], found["values"]["output"]), ("unreadable", "1920x1080"))
        with self.assertRaises(common.ApiError) as refused:
            self.save(ctx, {"cap": "60"})
        self.assertEqual(refused.exception.status, 409)
        self.assertIn("не читается", refused.exception.message)
        self.assertEqual(self.raw(root), b"{ \"profile\": \"metro\", ")
        self.assertIn("не читается", runtimes.preflight(ctx)[0]["text"])
        reset = runtimes.routes(ctx)[("POST", "/api/runtimes/cognac/reset")]
        with self.assertRaises(common.ApiError) as unconfirmed:
            reset({})
        self.assertEqual(unconfirmed.exception.status, 400)
        with self.assertRaises(common.ApiError) as preview:
            reset({"confirm": True})
        self.assertEqual(preview.exception.status, 409, "not in preview")
        self.assertEqual(self.raw(root), b"{ \"profile\": \"metro\", ")
        # A launcher that may write (not a preview, its usual settings): the unreadable file stays beside the new.
        ctx.can_run, ctx.isolated = True, False
        ctx.modules["runner"] = type("Runner", (), {"is_running": staticmethod(lambda: False),
                                                     "busy_kind": staticmethod(lambda: None)})
        ctx.game_running = lambda: False
        answer = reset({"confirm": True})
        self.assertEqual(answer["file"]["state"], "ok")
        self.assertEqual(self.on_disk(root), {key: runtimes._VE_DEFAULTS[key] for key in runtimes._VE_BASE_KEYS})
        with open(answer["kept"], "rb") as f:
            self.assertEqual(f.read(), b"{ \"profile\": \"metro\", ")
        with self.assertRaises(common.ApiError):
            reset({"confirm": True})            # it reads now: nothing to reset

    def test_the_file_gains_no_key_the_player_did_not_turn_on(self):
        root = self.package(declared=EVERY, files=LIBRARIES)
        ctx = self.ctx_for(root, pc="rtx4060")
        self.save(ctx, {"cap": "60"})
        self.assertEqual(self.on_disk(root), dict(OWNER, cap="60"), "the 22 keys of before, and nothing else")
        self.save(ctx, {"texture_pace": "on", "reflex": "on", "layer_mips_off_thread": "on"})
        self.assertEqual(self.on_disk(root), dict(OWNER, cap="60", texture_pace="on", reflex="on", layer_mips_off_thread="on"))
        self.save(ctx, {"texture_pace": "off", "reflex": "preset", "layer_mips_off_thread": "off"})
        self.assertEqual(self.on_disk(root), dict(OWNER, cap="60"), "switched off again: the key is gone, not kept as off")
        # Under a profile that turns a row on by itself, "off" must stand in the file: it is the player's word
        # against the profile's own line.
        self.save(ctx, {"profile": "metro-plus"})
        self.save(ctx, {"texture_pace": "off", "fast_shaders": "0"})
        disk = self.on_disk(root)
        self.assertEqual((disk["texture_pace"], disk["fast_shaders"], disk["upscaler_sharpener"]), ("off", "0", "rcas"))
        plan = runtimes.launch_plan(ctx)["expected"]
        self.assertIn(("picture", "texture_pace = off"), plan["options"])
        self.assertNotIn("COGNAC_FAST_SHADERS", plan["env"])
        self.save(ctx, {"profile": "metro"})
        self.assertEqual(self.on_disk(root), dict(OWNER, cap="60"))

    def test_a_profile_s_own_rows_are_shown_where_the_file_says_nothing(self):
        # Metro+ written by hand (or started once with bin\launch.ps1 -ProfileOnce): its options file turns the rows
        # on by itself, and the page says what the start does.
        root = self.package(settings=dict(OWNER, profile="metro-plus"), declared=EVERY)
        ctx = self.ctx_for(root)
        found = runtimes._ve_settings(ctx)
        self.assertEqual({key: found["values"][key] for key in features.PROFILE_EXTRAS["metro-plus"]},
                         features.PROFILE_EXTRAS["metro-plus"])
        self.assertEqual(runtimes.launch_plan(ctx)["expected"]["env"]["COGNAC_FAST_SHADERS"], "1")
        self.assertEqual(found["sharp_offer"]["value"], "1", "RCAS with the sharpness made for NIS: 1 is offered")
        self.assertEqual(self.on_disk(root), dict(OWNER, profile="metro-plus"), "and nothing was written by looking")
        partly = self.ctx_for(self.package(settings=dict(OWNER, profile="metro-plus"), declared=EARLIER))
        values = runtimes._ve_settings(partly)["values"]
        self.assertEqual((values["upscaler_sharpener"], values["fast_shaders"]), ("nis", "0"),
                         "a runtime that does not declare a row does not have it, whatever the options file says")

    def test_the_sharpness_of_the_other_filter_is_offered_never_set(self):
        root = self.package(declared=EVERY)
        ctx = self.ctx_for(root)
        found = runtimes._ve_settings(ctx)
        self.assertEqual(found["choices"]["sharp"], ["0", "0.2", "0.3", "0.4", "0.5", "0.6", "0.8", "1"])
        self.assertIn("RCAS 1 примерно равно NIS 0.4", found["sharp_note"])
        self.assertIsNone(found["sharp_offer"])
        rcas = self.save(ctx, {"upscaler_sharpener": "rcas"})
        self.assertEqual(rcas["values"]["sharp"], "0.4", "choosing the filter changes no other setting")
        self.assertEqual((rcas["sharp_offer"]["value"], rcas["sharp_offer"]["measured"]), ("1", True))
        taken = self.save(ctx, {"sharp": rcas["sharp_offer"]["value"]})
        self.assertEqual((taken["values"]["sharp"], taken["sharp_offer"]), ("1", None))
        back = self.save(ctx, {"upscaler_sharpener": "nis"})
        self.assertEqual((back["values"]["sharp"], back["sharp_offer"]["value"]), ("1", "0.4"))
        self.assertIsNone(self.save(ctx, {"sharp": "0.4"})["sharp_offer"])
        self.assertEqual(self.on_disk(root), OWNER)
        bare = runtimes._ve_settings(self.ctx_for(self.package(declared=EARLIER)))
        self.assertIsNone(bare["sharp_note"], "a runtime without RCAS: one filter, one scale, nothing to explain")

    def test_a_missing_file_reads_as_the_defaults(self):
        root = self.package()
        os.remove(os.path.join(root, "cognac-settings.json"))
        ctx = self.ctx_for(root)
        found = runtimes._ve_settings(ctx)
        self.assertEqual((found["file"]["state"], found["values"]["profile"]), ("missing", "clear"))


class WhatARuntimeDeclares(Case):
    def test_the_manifest_stays_as_released_launchers_take_it(self):
        root = self.package()
        with open(os.path.join(root, "cognac-runtime.json"), "rb") as f:
            self.assertEqual(f.read(), b'{\n  "format": 1,\n  "runtime": "Cognac"\n}\n')
        adapter = runtimes.ADAPTERS["cognac-package"]
        self.assertTrue(adapter.detect(root))
        with open(os.path.join(root, "cognac-runtime.json"), "w", encoding="utf-8") as f:
            json.dump({"format": 1, "runtime": "Cognac", "features": ["frame-warp"]}, f)
        self.assertEqual(adapter.detect(root), [], "features do not belong in cognac-runtime.json")
        self.assertEqual(runtimes._ve_declared(root), SHIPPED, "they are read from cognac-features.json")

    def test_only_what_is_declared_is_offered_and_the_rest_says_why(self):
        bare = self.package(declared=None)
        ctx = self.ctx_for(bare)
        found = runtimes._ve_settings(ctx)
        self.assertEqual((found["features"], found["features_file"]["state"]), ([], "missing"))
        rows = {row["key"]: row for row in found["optional"]}
        self.assertEqual(set(rows), set(features.KEYS))
        for key in ("frame_warp", "neural", "async_compute", "reflex", "weather_fix", "game_clock", "fast_shaders",
                    "upscaler_sharpener", "pipeline_prewarm", "weather", "time"):
            self.assertFalse(rows[key]["available"], key)
            self.assertTrue(rows[key]["reason"], key)
        self.assertEqual(rows["weather"]["reason"], "В этом рантайме нет выбора погоды и времени.")
        for key in ("detail", "texture_detail", "native_math", "shadow_blocks_fix", "fg", "fg_gen"):
            self.assertTrue(rows[key]["available"], key)
        self.assertEqual({v["value"]: bool(v["reason"]) for v in rows["fg"]["values"]},
                         {"off": False, "2x": False, "3x": True, "4x": True, "5x": True, "6x": True})
        for key, row in rows.items():
            self.assertEqual(found["values"][key], row["default"], f"{key} is off by default")
            self.assertTrue(row["restart"])
        self.assertEqual([row["key"] for row in found["optional"] if row["experimental"]],
                         ["dlss_reactive_mask", "anisotropy_all", "texture_pace", "fast_shaders", "mfg_unlocker",
                          "pipeline_prewarm", "frame_warp", "frame_warp_deg", "neural", "async_compute",
                          "layer_mips_off_thread", "weather", "time"])
        self.assertEqual(found["experimental_on"], [])
        for patch in ({"frame_warp": "1"}, {"neural": "1"}, {"reflex": "on"}, {"fg": "4x"}, {"weather": "rain"},
                      {"upscaler_sharpener": "rcas"}, {"async_compute": "1"}, {"layer_mips_off_thread": "on"}):
            with self.assertRaises(common.ApiError) as refused:
                self.save(ctx, patch)
            self.assertEqual(refused.exception.status, 409, patch)
            self.assertTrue(refused.exception.message)
        self.assertEqual(self.on_disk(bare), OWNER, "nothing a runtime does not declare is ever written")
        self.save(ctx, {"fg": "2x", "detail": "1", "native_math": "0", "shadow_blocks_fix": "1", "texture_detail": "1"})
        self.assertEqual(self.on_disk(bare)["fg"], "2x")
        broken = self.package(declared=SHIPPED)
        with open(os.path.join(broken, "cognac-features.json"), "w", encoding="utf-8") as f:
            f.write("{ not json")
        self.assertEqual(runtimes._ve_settings(self.ctx_for(broken))["features_file"]["state"], "broken")
        self.assertEqual(runtimes._ve_declared(broken), [])

    def test_frame_generation_up_to_six_times_with_its_generator(self):
        root = self.package()                                  # the shipped list: fg-2x..6x, fg-dlss, fg-mvfg
        ctx = self.ctx_for(root, pc="rtx4060")
        found = self.save(ctx, {"fg": "6x"})
        self.assertEqual((found["values"]["fg"], found["values"]["fg_gen"]), ("6x", "auto"))
        plan = runtimes.launch_plan(ctx)
        self.assertEqual((plan["expected"]["env"]["COGNAC_FRAME_GENERATION"], plan["expected"]["env"]["COGNAC_FRAME_GENERATOR"]),
                         ("6x", "mvfg"))
        self.assertEqual((plan["describe"]["frame_gen"], plan["describe"]["frame_generator"]), (6, "mvfg"))
        with self.assertRaises(common.ApiError) as fsr:
            self.save(ctx, {"fg_gen": "fsr"})
        self.assertIn("FSR создаёт один кадр", fsr.exception.message)
        self.save(ctx, {"fg": "2x", "fg_gen": "dlss"})         # an RTX 40: DLSS frame generation by itself
        self.assertEqual(runtimes.launch_plan(ctx)["expected"]["env"]["COGNAC_FRAME_GENERATOR"], "dlss")
        self.save(ctx, {"upscaler": "off"})
        self.assertEqual(self.on_disk(root)["fg"], "off", "no frame generation without an upscaler, as before")
        older = self.ctx_for(self.package(), pc="rtx3060")     # an RTX 30: only through the unlocker, named so
        with self.assertRaises(common.ApiError) as needs:
            self.save(older, {"fg": "2x", "fg_gen": "dlss"})
        self.assertIn("MFG-Unlocker", needs.exception.message)
        rows = {row["key"]: row for row in runtimes._ve_settings(older)["optional"]}
        self.assertFalse(rows["mfg_unlocker"]["available"], "its library is not installed")
        self.assertIn("Компоненты", rows["mfg_unlocker"]["reason"])
        radeon = self.ctx_for(self.package(), pc="radeon")
        rows = {row["key"]: row for row in runtimes._ve_settings(radeon)["optional"]}
        self.assertTrue(next(v for v in rows["reflex"]["values"] if v["value"] == "on")["reason"])
        self.assertFalse(rows["frame_warp"]["available"])
        self.save(radeon, {"fg": "4x"})                        # MVFG works on any card

    def test_frame_warp_pairings_are_refused_with_the_reason(self):
        root = self.package(declared=EVERY, files=LIBRARIES + ("dlss\\nvngx_dlssnr.dll",))
        ctx = self.ctx_for(root, pc="rtx4060")
        self.save(ctx, {"frame_warp": "1", "frame_warp_deg": "2.5", "neural": "1"})
        found = runtimes._ve_settings(ctx)
        self.assertEqual(found["experimental_on"], ["frame_warp", "neural"])
        self.assertEqual(self.on_disk(root)["frame_warp_deg"], "2.5")
        with self.assertRaises(common.ApiError):
            self.save(ctx, {"frame_warp_deg": "4.5"})
        with self.assertRaises(common.ApiError) as refused:
            self.save(ctx, {"fg": "2x"})                       # FSR frame generation: never with Frame Warp
        self.assertEqual(refused.exception.status, 409)
        self.assertIn("Frame Warp нельзя совмещать с генерацией кадров FSR", refused.exception.message)
        self.assertEqual(self.on_disk(root)["fg"], "off")
        self.save(ctx, {"fg": "2x", "fg_gen": "dlss"})         # declared here: "frame-warp-with-dlss-fg"
        strict = self.package(declared=[f for f in EVERY if not f.startswith("frame-warp-with")],
                              files=LIBRARIES + ("dlss\\nvngx_dlssnr.dll",))
        other = self.ctx_for(strict, pc="rtx4060")
        self.save(other, {"frame_warp": "1"})
        with self.assertRaises(common.ApiError) as undeclared:
            self.save(other, {"fg": "2x", "fg_gen": "dlss"})
        self.assertIn("frame-warp-with-dlss-fg", undeclared.exception.message)
        rows = {row["key"]: row for row in runtimes._ve_settings(other)["optional"]}
        self.assertTrue(next(v for v in rows["fg"]["values"] if v["value"] == "2x")["reason"])

    def test_metro_plus_and_its_extras(self):
        root = self.package(declared=EVERY)
        ctx = self.ctx_for(root)
        found = runtimes._ve_settings(ctx)
        self.assertIn("metro-plus", found["choices"]["profile"])
        self.assertIn("ещё не проверен в игре", found["profile_notes"]["metro-plus"])
        self.assertIn("F10", found["profile_notes"]["metro-plus"])
        plus = self.save(ctx, {"profile": "metro-plus"})["values"]
        self.assertEqual({key: plus[key] for key in features.PROFILE_EXTRAS["metro-plus"]}, features.PROFILE_EXTRAS["metro-plus"])
        # Its RCAS filter reads the number differently: RCAS 1 is about NIS 0.4, so Metro+ takes 1 with it.
        self.assertEqual((plus["scale"], plus["preset"], plus["sharp"], plus["af"], plus["output"]),
                         ("0.667", "K", "1", "16x", "2560x1440"))
        self.assertEqual(plus["layer_mips_off_thread"], "off", "not part of Metro+")
        plan = runtimes.launch_plan(ctx)["expected"]
        self.assertEqual((plan["preset"], plan["env"]["COGNAC_FAST_SHADERS"], plan["env"]["COGNAC_SHARPENING"]),
                         ("settings-metro-plus.ini", "1", "1"))
        new = ["dlss_reactive_mask", "anisotropy_all", "texture_pace", "fast_shaders", "pipeline_prewarm"]
        self.assertEqual(runtimes._ve_settings(ctx)["experimental_on"], new)
        self.assertEqual(runtimes.launch_plan(ctx)["describe"]["experimental"], new, "a failed start offers the safe one")
        safe = runtimes.launch_plan(ctx, safe=True)
        self.assertEqual((safe["describe"]["experimental"], safe["expected"]["preset"]), ([], "settings-metro.ini"))
        self.assertIn(("picture", "upscaler_sharpener = rcas"), plan["options"])
        back = self.save(ctx, {"profile": "metro"})["values"]
        self.assertEqual({key: back[key] for key in features.PROFILE_EXTRAS["metro-plus"]},
                         {key: features.ROWS[key]["default"] for key in features.PROFILE_EXTRAS["metro-plus"]})
        self.assertEqual(back["sharp"], "0.4", "Metro and the fixed 2K mode stay at 0.4")
        self.assertEqual(self.on_disk(root), OWNER, "and the file is the owner's again: no key of Metro+ is left in it")
        # Left for a profile that says nothing of sharpness, the 1 goes back with the filter (NIS at 1 is harsh).
        self.save(ctx, {"profile": "metro-plus"})
        self.assertEqual(self.save(ctx, {"profile": "clear"})["values"]["sharp"], "0.4")
        self.save(ctx, {"profile": "metro-plus"})
        self.assertEqual(self.save(ctx, {"profile": "clear", "sharp": "0.6"})["values"]["sharp"], "0.6", "the player's own value")
        partly = self.ctx_for(self.package(declared=EARLIER))
        values = self.save(partly, {"profile": "metro-plus"})["values"]
        self.assertEqual(values["fast_shaders"], "0", "not declared by this runtime: not turned on")
        self.assertEqual((values["upscaler_sharpener"], values["sharp"]), ("nis", "0.4"),
                         "no RCAS in this runtime: the sharpness stays the one made for NIS")
        self.assertIn("Активный рантайм не объявляет", runtimes._ve_settings(partly)["profile_notes"]["metro-plus"])
        old = self.package()
        os.remove(os.path.join(old, "tools", "presets", "settings-metro-plus.ini"))
        self.assertNotIn("metro-plus", runtimes._ve_settings(self.ctx_for(old))["choices"]["profile"])
        with self.assertRaises(common.ApiError):
            self.save(self.ctx_for(old), {"profile": "metro-plus"})


class BeforeAndAfterAStart(Case):
    def test_a_runtime_folder_without_the_dlss_files(self):
        root = self.package(files=("fsr\\amd_fidelityfx_loader_dx12.dll",))       # DLSS chosen, no bin\dlss at all
        ctx = self.ctx_for(root, with_components=True)
        info = runtimes.cognac_info(ctx)
        self.assertEqual((info["files"]["dlss"], info["files_state"]["dlss"]), (False, "missing"))
        found = runtimes.notices(ctx)
        self.assertEqual([(a["id"], a["level"], a["when"]) for a in found["alerts"]], [("upscaler-missing", "bad", "before")])
        self.assertEqual(found["alerts"][0]["text"], "DLSS выбран, но библиотека не установлена — игра запустится со "
                                                      "встроенным масштабированием и без резкости.")
        self.assertEqual(found["alerts"][0]["action"]["page"], "components")
        page = runtimes._ve_check(ctx)
        self.assertEqual(page["alerts"], found["alerts"])
        self.assertIn("недоступно", next(c["text"] for c in page["checks"] if c["label"] == "DLSS в рантайме"))
        self.assertEqual(hardware.pc(ctx)["alerts"], found["alerts"], "the same on every page")
        self.save(ctx, {"upscaler": "fsr"})                    # the FSR file is there, but it is not AMD's
        self.assertEqual([a["id"] for a in runtimes.notices(ctx)["alerts"]], ["upscaler-unverified"])
        self.save(ctx, {"upscaler": "off"})
        self.assertEqual(runtimes.notices(ctx)["alerts"], [])

    def test_a_library_that_does_not_pass_its_check(self):
        root = self.package()                                  # a made-up nvngx_dlss.dll: not NVIDIA's bytes
        with_check = self.ctx_for(root, with_components=True)
        self.assertEqual(runtimes.cognac_info(with_check)["files_state"]["dlss"], "changed")
        self.assertEqual([a["id"] for a in runtimes.notices(with_check)["alerts"]], ["upscaler-unverified"])
        without = self.ctx_for(root)                           # the components module did not load: by presence
        self.assertEqual(runtimes.cognac_info(without)["files_state"]["dlss"], "ok")
        self.assertEqual(runtimes.notices(without)["alerts"], [])

    def test_the_last_run_s_own_log(self):
        root = self.package()
        os.makedirs(os.path.join(root, "logs"))
        with open(os.path.join(root, "logs", "play.log"), "w", encoding="utf-8") as f:
            f.write("Cognac build   v9\nlaunch         --console series-s --execute; COGNAC_UPSCALER=dlss COGNAC_RESOLUTION=2560x1440\n"
                    "gpu            NVIDIA GeForce RTX 3060 (vendor 0x10de, device 0x2504), driver 32.0.16.1088 (NVIDIA 610.88), 12113 MB of its own memory, x\n"
                    "dlss           DLSS not there: no nvngx_dlss.dll in the model folder\n")
        ctx = self.ctx_for(root)
        alerts = runtimes.notices(ctx)["alerts"]
        self.assertEqual([(a["id"], a["when"]) for a in alerts], [("upscaler-not-found", "after")])
        self.assertIn("no nvngx_dlss.dll", alerts[0]["text"])
        used = hardware.pc(ctx)["used"]
        self.assertEqual((used["known"], used["model"], used["matches"]), (True, "RTX 3060", ["pci-10de-2504-397d1462-0"]))

    def test_a_safe_start_is_offered_after_a_failed_start_with_an_experimental_feature(self):
        root = self.package(settings=dict(OWNER, frame_warp="1"), declared=EVERY)
        ctx = self.ctx_for(root, pc="rtx4060")
        self.assertIsNone(runtimes.safe_offer(ctx))
        snap = {"busy": False, "kind": "play", "settled": True, "tone": "bad", "verdict": "crashed", "stop": None,
                "ended_at": 100.0, "verdict_text": "Игра завершилась с ошибкой",
                "describe": {"experimental": ["frame_warp"], "safe": False}}
        ctx.modules["runner"] = type("Runner", (), {"SUP": type("Sup", (), {"snapshot": staticmethod(lambda: dict(snap))})})
        offer = runtimes.safe_offer(ctx)
        self.assertEqual(offer["features"], ["Reflex 2 Frame Warp"])
        self.assertIn("Игра завершилась с ошибкой", offer["text"])
        self.assertEqual(runtimes.notices(ctx)["safe_offer"], offer)
        fresh = common.Context(repo=ctx.repo, settings_dir=ctx.settings_dir, can_run=False, core=core)
        fresh.modules.update(runtimes=runtimes)
        self.assertEqual(runtimes.safe_offer(fresh)["features"], ["Reflex 2 Frame Warp"], "still offered after a restart")
        # Not after a start the player stopped, nor after one without experimental features, nor after a safe one.
        for change in ({"stop": {"how": "close"}}, {"describe": {"experimental": [], "safe": False}},
                       {"describe": {"experimental": [], "safe": True}}, {"tone": "ok", "verdict": "ok"}):
            other = self.ctx_for(self.package(settings=dict(OWNER, frame_warp="1"), declared=EVERY), pc="rtx4060")
            changed = dict(snap, **change)
            other.modules["runner"] = type("Runner", (), {"SUP": type("Sup", (), {"snapshot": staticmethod(lambda c=changed: dict(c))})})
            self.assertIsNone(runtimes.safe_offer(other), change)
        # A later start that went well takes the offer back; so does switching the feature off.
        snap.update(tone="ok", verdict="ok", ended_at=200.0, describe={"experimental": [], "safe": True})
        self.assertIsNone(runtimes.safe_offer(ctx))
        self.assertIsNone(runtimes.safe_offer(fresh))
        snap.update(tone="bad", verdict="crashed", ended_at=300.0, describe={"experimental": ["frame_warp"], "safe": False})
        self.assertIsNotNone(runtimes.safe_offer(ctx))
        self.save(ctx, {"frame_warp": "0"})
        self.assertIsNone(runtimes.safe_offer(ctx))


    def test_a_failed_start_with_only_the_unlocker_on_offers_the_safe_one(self):
        # MFG-Unlocker is third-party code in the game's process: the first thing to turn off when a start fails.
        root = self.package(settings=dict(OWNER, fg="2x", fg_gen="dlss", mfg_unlocker="1"), declared=EVERY,
                            files=LIBRARIES + ("mfg\\MFGUnlocker.dll",))
        ctx = self.ctx_for(root, pc="rtx3060")
        plan = runtimes.launch_plan(ctx)
        self.assertEqual((plan["describe"]["experimental"], plan["expected"]["env"]["COGNAC_MFG_UNLOCKER"]),
                         (["mfg_unlocker"], "1"))
        snap = {"busy": False, "kind": "play", "settled": True, "tone": "bad", "verdict": "crashed", "stop": None,
                "ended_at": 100.0, "verdict_text": "Игра завершилась с ошибкой", "describe": plan["describe"]}
        ctx.modules["runner"] = type("Runner", (), {"SUP": type("Sup", (), {"snapshot": staticmethod(lambda: dict(snap))})})
        self.assertIn("MFG-Unlocker", runtimes.safe_offer(ctx)["features"][0])
        safe = runtimes.launch_plan(ctx, safe=True)
        self.assertEqual((safe["describe"]["experimental"], safe["expected"]["env"]["COGNAC_MFG_UNLOCKER"]), ([], "0"))
        self.assertEqual(self.on_disk(root)["mfg_unlocker"], "1", "the settings stay")


class TheStartsCommand(Case):
    def test_always_the_profile_mode_with_a_label_and_a_safe_start(self):
        root = self.package(settings=dict(OWNER, frame_warp="1", reflex="on"), declared=EVERY,
                            user_env="COGNAC_RESOLUTION=1920x1080\nCOGNAC_UPSCALER_SCALE=0.5\n")
        ctx = self.ctx_for(root, pc="rtx4060")
        before = self.raw(root)
        for plan in (runtimes.launch_plan(ctx), runtimes.launch_plan(ctx, prepare=True), runtimes.launch_plan(ctx, safe=True),
                     runtimes.launch_plan(ctx, label="ab-1.a")):
            argv = plan["argv"]
            self.assertEqual(argv[argv.index("-CognacMode") + 1], "clear", "never a start that takes user.env as it is")
            self.assertEqual(argv[argv.index("-GameDirectory") + 1], self.game)
            self.assertIn("-SeriesS", argv)
            self.assertEqual(plan["expected"]["output"], "2560x1440")
            self.assertEqual(plan["expected"]["overridden"]["COGNAC_RESOLUTION"], ["1920x1080", "2560x1440"])
        normal = runtimes.launch_plan(ctx)
        self.assertNotIn("-Set", normal["argv"])
        self.assertEqual(normal["argv"][normal["argv"].index("-Label") + 1], "cognac-play")
        self.assertEqual((normal["describe"]["experimental"], normal["describe"]["safe"]), (["frame_warp"], False))
        labelled = runtimes.launch_plan(ctx, label="ab-1.a")["argv"]
        self.assertEqual(labelled[labelled.index("-Label") + 1], "ab-1.a")
        with self.assertRaises(common.ApiError):
            runtimes.launch_plan(ctx, label="two words")
        safe = runtimes.launch_plan(ctx, safe=True)
        self.assertIn("-SafeMode", safe["argv"], "the shipped script leaves the experimental rows out itself")
        self.assertNotIn("-Set", safe["argv"])
        self.assertNotIn("-SafeMode", normal["argv"])
        self.assertNotIn("COGNAC_FRAME_WARP", safe["expected"]["env"])
        self.assertEqual((safe["expected"]["env"]["COGNAC_SAFE_MODE"], safe["expected"]["env"]["COGNAC_REFLEX"]), ("1", "on"))
        self.assertEqual((safe["describe"]["safe"], safe["describe"]["experimental"]), (True, []))
        self.assertIn("настройки не изменены", " ".join(safe["notes"]))
        self.assertEqual(self.raw(root), before, "a safe start writes nothing")

    OLD_SCRIPT = ("# an older package's script\nparam([switch]$SeriesS)\n"
                  "        $allowed = @{\n"
                  "            profile='metro|clear|quality|balanced|performance|stable25|city|classic'; console='series-s|series-x'\n"
                  "            sharp='0|0.2|0.3|0.4|0.5|0.6'; fg='off|2x'; af='8x|16x'\n"
                  "        }\n"
                  "if ($cfg.profile -eq 'metro') {\n    $profileSwitches += 'COGNAC_CITY_DETAIL=1'\n}\n")

    def old_package(self, **kw) -> str:
        root = self.package(**kw)
        with open(os.path.join(root, "bin", "launch.ps1"), "w", encoding="utf-8") as f:
            f.write(self.OLD_SCRIPT)
        return root

    def test_a_package_with_a_script_of_before_the_table(self):
        root = self.old_package(settings=dict(OWNER, texture_detail="1", frame_warp="1"), declared=EVERY)
        ctx = self.ctx_for(root, pc="rtx4060")
        plan = runtimes.launch_plan(ctx)
        self.assertEqual(plan["argv"][plan["argv"].index("-Set") + 1],
                         "COGNAC_TEXTURE_DETAIL=1,COGNAC_FRAME_WARP=1,COGNAC_FRAME_WARP_MAX_DEG=1.9,COGNAC_CITY_DETAIL=")
        self.assertIn("City Detail", " ".join(plan["notes"]))
        # Its safe start: the script has no -SafeMode, so the variables are taken away by -Set.
        safe = runtimes.launch_plan(ctx, safe=True)
        self.assertNotIn("-SafeMode", safe["argv"])
        words = safe["argv"][safe["argv"].index("-Set") + 1].split(",")
        self.assertEqual(words[0], "COGNAC_SAFE_MODE=1")
        self.assertEqual(set(words[1:1 + len(features.EXPERIMENTAL_ENV)]),
                         {f"{name}={value}" for name, value in features.SAFE_VALUES.items()})
        self.assertNotIn("COGNAC_FRAME_WARP=1", words)
        self.assertIn("COGNAC_TEXTURE_DETAIL=1", words)

    def test_an_older_package_is_never_given_a_value_its_script_does_not_list(self):
        root = self.old_package(declared=EVERY)                 # even with Metro+'s options file in its folder
        ctx = self.ctx_for(root, pc="rtx4060")
        found = runtimes._ve_settings(ctx)
        self.assertEqual(found["choices"]["sharp"], ["0", "0.2", "0.3", "0.4", "0.5", "0.6"])
        self.assertNotIn("metro-plus", found["choices"]["profile"])
        self.assertEqual(found["choices"]["fg"], ["off", "2x"])
        self.assertIsNone(found["sharp_offer"])
        self.assertIsNone(found["sharp_note"], "no RCAS to speak of")
        info = runtimes.cognac_info(ctx)
        self.assertEqual((info["choices"]["sharp"], info["choices"]["fg"], "metro-plus" in info["profiles"]),
                         (["0", "0.2", "0.3", "0.4", "0.5", "0.6"], ["off", "2x"], False))
        for patch in ({"sharp": "1"}, {"sharp": "0.8"}, {"profile": "metro-plus"}, {"fg": "3x"}):
            with self.assertRaises(common.ApiError) as refused:
                self.save(ctx, patch)
            self.assertEqual(refused.exception.status, 400, patch)
        rows = {row["key"]: row for row in found["optional"]}
        self.assertTrue(next(v for v in rows["fg"]["values"] if v["value"] == "3x")["reason"])
        for key in ("shadow_blocks_fix", "upscaler_sharpener", "layer_mips_off_thread", "async_compute"):
            self.assertFalse(rows[key]["available"], key)
            self.assertIn("не дописывает строки", rows[key]["reason"])
        with self.assertRaises(common.ApiError):
            self.save(ctx, {"shadow_blocks_fix": "1"})
        self.assertEqual(self.on_disk(root), OWNER)
        self.save(ctx, {"sharp": "0.6", "texture_detail": "1"})   # what it does take is saved as ever
        self.assertEqual(self.on_disk(root), dict(OWNER, sharp="0.6", texture_detail="1"))
        # A file that already holds a newer package's value (the runtime was put back to the older one): shown, and
        # the start is stopped with the reason before the script would stop it without one.
        held = self.old_package(settings=dict(OWNER, sharp="1", profile="metro-plus"))
        other = self.ctx_for(held)
        page = runtimes._ve_settings(other)
        self.assertEqual({r["key"]: (r["value"], r["newer"]) for r in page["file"]["refused"]},
                         {"sharp": ("1", True), "profile": ("metro-plus", True)})
        problem = runtimes.preflight(other)[0]["text"]
        self.assertIn("sharp=1", problem)
        self.assertIn("Эта сборка рантайма не принимает: profile, sharp", problem)
        with self.assertRaises(common.ApiError):
            runtimes.launch_plan(other)
        self.save(other, {"sharp": "0.4", "profile": "metro"})
        self.assertEqual(runtimes.preflight(other), [])
        self.assertEqual(self.on_disk(held), OWNER)


class TheFirstPage(Case):
    """GET /api/runner/preflight with a Cognac package active: the page "Играть" shows the start of that package, the
    same answer launch_plan gives with the command."""

    OLD = {"profile_id": "rtx3060", "profile_name": "RTX 3060", "console": "series-x", "upscaler": "stretch",
           "output": [1920, 1080], "render": [1280, 720], "fps_cap": 30, "ray_tracing": False,
           "summary": ["Series X", "stretch"], "warnings": ["d3d12\\Get-NVIDIA-DLSS.cmd downloads them"]}

    def first_page(self, ctx) -> dict:
        ctx.modules.pop("hardware", None)       # this PC's own memory and drives are not this test's
        ctx.modules["config"] = types.SimpleNamespace(
            describe=lambda _ctx: dict(self.OLD),
            play_command=lambda _ctx, prepare_only=False: ["powershell", "-SkipMemoryCheck"])
        supervisor = runner.Supervisor(runner.Hooks(core))
        supervisor.attach(ctx)
        return supervisor.preflight()

    def test_it_shows_what_the_start_gives_the_runtime(self):
        root = self.package()
        ctx = self.ctx_for(root)
        page = self.first_page(ctx)
        found = page["describe"]
        self.assertEqual(found["summary"], ["Series S", "профиль «Город · Metro»", "DLSS, пресет K: 1712×960 → 2560×1440",
                                            "до 120 кадров/с", "без рамки, во весь экран"])
        self.assertEqual((found["runtime"], found["console"], found["output"], found["render"], found["fps_cap"],
                          found["fullscreen"], found["upscaler_text"]),
                         ("cognac-package", "series-s", [2560, 1440], [1712, 960], 120, True, "DLSS, пресет K"))
        self.assertEqual(found["profile_name"], "Cognac: Город · Metro")
        plan = runtimes.launch_plan(ctx)
        self.assertEqual(found, plan["describe"], "one description: before the start, and of the run")
        passed = plan["expected"]["env"]
        self.assertEqual((passed["COGNAC_RESOLUTION"], passed["COGNAC_DLSS_PRESET"], passed["COGNAC_FRAME_RATE"]),
                         ("2560x1440", "K", "120"))
        self.assertEqual((page["warnings"], page["describe_error"], page["refusal"]), ([], None, None),
                         "nothing of the script runtime's settings, and no file of its folder is named")
        self.assertNotIn("Get-NVIDIA", json.dumps(page, ensure_ascii=False))

    def test_it_follows_the_settings_of_the_package(self):
        root = self.package()
        ctx = self.ctx_for(root)
        self.save(ctx, {"console": "series-x", "output": "3840x2160", "scale": "0.5", "upscaler": "fsr", "cap": "60",
                        "mode": "windowed", "fg": "2x"})
        self.assertEqual(self.first_page(ctx)["describe"]["summary"],
                         ["Series X", "профиль «Город · Metro»", "FSR: 1920×1088 → 3840×2160", "генерация кадров 2× (FSR)",
                          "до 60 кадров/с", "в окне"])
        self.save(ctx, {"upscaler": "off"})
        found = self.first_page(ctx)["describe"]
        self.assertEqual((found["summary"][2], found["render"], found["render_scale"]),
                         ("апскейлер игры, вывод 3840×2160", None, None), "the title then picks its own size")
        self.assertNotIn("DLSS", found["smoothing"])

    def test_a_safe_start_names_the_profile_it_takes(self):
        root = self.package(declared=EVERY)
        ctx = self.ctx_for(root)
        self.save(ctx, {"profile": "metro-plus"})
        self.assertEqual(self.first_page(ctx)["describe"]["summary"][1], "профиль «Metro+ 2К»")
        safe = runtimes.launch_plan(ctx, safe=True)["describe"]
        self.assertEqual((safe["profile_id"], safe["summary"][1], safe["safe"]),
                         ("cognac-metro", "профиль «Город · Metro»", True))
        self.assertIn("безопасный запуск", safe["summary"][-1])

    def test_without_a_game_folder_the_settings_are_still_told(self):
        ctx = self.ctx_for(self.package())
        ctx.update_settings(game_dir="")
        page = self.first_page(ctx)
        self.assertEqual(page["describe"]["output"], [2560, 1440])
        self.assertTrue(page["refusal"])

    def test_another_runtime_keeps_its_own_page(self):
        ctx = self.ctx_for()
        self.assertIsNone(runtimes.package_describe(ctx))
        page = self.first_page(ctx)
        self.assertEqual(page["describe"], self.OLD)
        self.assertEqual([w["source"] for w in page["warnings"]], ["config"])


class TwoRuntimesSideBySide(Case):
    def test_listed_together_and_switched_with_one_call_there_and_back(self):
        stable = self.package("Cognac", settings=OWNER, declared=SHIPPED, build="Cognac v1.4.0.0 - City (made up)")
        nxt = self.package("Cognac Next", settings=dict(OWNER, cap="60"), declared=EVERY, label="Cognac Next",
                           experimental=True, brand=False, build="Cognac Next v0.7.4.1 - VODKA base (made up)")
        ctx = self.ctx_for(stable, nxt, pc="rtx4060")
        listing = runtimes.listing(ctx)
        by_kind = {view["kind"]: view for view in listing["runtimes"]}
        self.assertEqual(set(by_kind), {"Cognac", "Cognac Next"})
        first, second = by_kind["Cognac"], by_kind["Cognac Next"]
        self.assertEqual((first["active"], first["experimental"], first["version"]), (True, False, "1.4.0.0"))
        self.assertEqual((second["active"], second["experimental"], second["version"], second["status"]),
                         (False, True, "0.7.4.1", "supported"))
        self.assertTrue(second["label"].startswith("Cognac Next"))
        self.assertEqual(first["runtime_features"], SHIPPED)
        self.assertIn("frame-warp", second["runtime_features"])
        self.assertEqual((first["own_data"], first["own_cache"]), (os.path.join(stable, "data"), os.path.join(stable, "cache")))
        self.assertEqual((second["own_data"], second["own_cache"]), (os.path.join(nxt, "data"), os.path.join(nxt, "cache")))
        self.assertTrue(any("build mark" in str(note) for note in second["notes"]),
                        "a package named in cognac-features.json is taken without the build's mark, and it is said")
        # The switches follow the active runtime.
        rows = {row["key"]: row for row in runtimes._ve_settings(ctx)["optional"]}
        self.assertFalse(rows["frame_warp"]["available"])
        activate = runtimes.routes(ctx)[("POST", "/api/runtimes/activate")]
        activate({"id": second["id"]})
        found = runtimes._ve_settings(ctx)
        self.assertEqual((found["root"], found["values"]["cap"], found["features_file"]["label"], found["features_file"]["experimental"]),
                         (nxt, "60", "Cognac Next", True))
        self.assertTrue({row["key"]: row for row in found["optional"]}["frame_warp"]["available"])
        plan = runtimes.launch_plan(ctx)
        self.assertEqual((plan["cwd"], plan["runtime"]["kind"]), (nxt, "Cognac Next"))
        self.assertEqual(hardware.pc(ctx)["runtime"]["label"], "Cognac Next")
        self.assertEqual(hardware.pc(ctx)["drives"]["cache"]["path"], os.path.join(nxt, "cache"))
        self.save(ctx, {"frame_warp": "1"})
        self.assertNotIn("frame_warp", self.on_disk(stable), "each package keeps its own settings")
        activate({"id": first["id"]})                           # and back, with one call
        self.assertEqual(runtimes._ve_settings(ctx)["root"], stable)
        self.assertEqual(runtimes.launch_plan(ctx)["cwd"], stable)
        self.assertEqual(self.on_disk(nxt)["frame_warp"], "1", "and what was set there is still there")

    def test_both_folders_beside_the_launcher_are_listed_and_the_choice_is_kept(self):
        app = os.path.join(self.tmp, "Cognac Launcher")
        stable = self.package(os.path.join("Cognac Launcher", "runtime"), declared=SHIPPED)
        nxt = self.package(os.path.join("Cognac Launcher", "runtime-next"), declared=EVERY, label="Cognac Next (VODKA v0.7.4)",
                           experimental=True, brand=False, build="Cognac Next v0.7.4.1 (made up)")
        settings = os.path.join(self.tmp, "settings own")

        def launcher():
            ctx = common.Context(repo=app, settings_dir=settings, can_run=False, core=core)
            ctx.update_settings(game_dir=self.game)
            ctx.modules.update(runtimes=runtimes, hardware=hardware)
            ctx.hardware_fixture = fixtures.fixture("rtx4060")
            runtimes.start(ctx)
            return ctx

        ctx = launcher()
        self.assertEqual([place for place, _source in runtimes.own_places(ctx)], [stable, nxt])
        shown = {view["path"]: view for view in runtimes.listing(ctx)["runtimes"]}
        self.assertEqual(set(shown), {stable, nxt})
        self.assertEqual((shown[stable]["active"], shown[stable]["experimental"], shown[stable]["kind"]), (True, False, "Cognac"))
        self.assertEqual((shown[nxt]["active"], shown[nxt]["experimental"], shown[nxt]["kind"], shown[nxt]["status"]),
                         (False, True, "Cognac Next (VODKA v0.7.4)", "supported"))
        self.assertEqual({shown[stable]["source"], shown[nxt]["source"]}, {"bundled"})
        # One click, and the choice is the settings' from then on: another start of the launcher does not undo it.
        runtimes.routes(ctx)[("POST", "/api/runtimes/activate")]({"id": shown[nxt]["id"]})
        again = launcher()
        self.assertEqual(runtimes.active(again)["path"], nxt)
        self.assertEqual(runtimes._ve_settings(again)["features_file"]["label"], "Cognac Next (VODKA v0.7.4)")
        runtimes.routes(again)[("POST", "/api/runtimes/activate")]({"id": shown[stable]["id"]})
        self.assertEqual(runtimes.active(launcher())["path"], stable)
        # Only the experimental one beside the launcher: it is listed, and it is the one there is.
        alone = os.path.join(self.tmp, "Only Next")
        only = self.package(os.path.join("Only Next", "runtime-next"), declared=EVERY, label="Cognac Next", experimental=True, brand=False)
        ctx = common.Context(repo=alone, settings_dir=os.path.join(self.tmp, "settings alone"), can_run=False, core=core)
        ctx.modules.update(runtimes=runtimes, hardware=hardware)
        runtimes.start(ctx)
        self.assertEqual(runtimes.active(ctx)["path"], only)
        # In a source checkout `runtime-next` is Cognac Next's source tree: a program built there is not listed.
        checkout = os.path.join(self.tmp, "Checkout")
        fixtures.make_pe(os.path.join(checkout, "runtime-next", "target", "release", "Cognac.exe"), words=fixtures.WORDS,
                         size=1024 * 1024 + 100)
        ctx = common.Context(repo=checkout, settings_dir=os.path.join(self.tmp, "settings checkout"), can_run=False, core=core)
        ctx.modules.update(runtimes=runtimes, hardware=hardware)
        runtimes.start(ctx)
        self.assertEqual(runtimes.listing(ctx)["runtimes"], [])

    def test_an_unbranded_executable_needs_the_package_s_own_word(self):
        plain = self.package("Plain", brand=False, declared=SHIPPED)
        record = runtimes.identify(plain)[0]
        self.assertEqual(record["status"], "unsupported")
        named = self.package("Named", brand=False, declared=SHIPPED, label="Cognac Next")
        self.assertEqual(runtimes.identify(named)[0]["status"], "supported")


if __name__ == "__main__":
    unittest.main()
