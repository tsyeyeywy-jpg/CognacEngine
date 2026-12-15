#!/usr/bin/env python3
"""The page "Подбор настроек" (launcher/cognac/backend/tuning.py) and what the Cognac pages are told about a PC.

    python -I tests/test_cognac_tuning.py

Every PC is TEST DATA (launcher/cognac/tools/fixtures.py), every runtime package is made up in a temp folder, and the
game is never started: where a start is run at all (the launch check, skipped without Windows PowerShell), the
"executable" is the stand-in that writes down what it was given.

Covered: the plan for the owner's reference PC (RTX 3060 12 GB, 1440p, «Качество») is profile metro, Series S,
2560x1440, scale 0.667, DLSS preset K, sharpness 0.4, AF 16x, frame generation off, and never another output size;
an RTX 4060 8 GB gets its own label and values and nothing of another card's name in any payload a Cognac page
draws; a configuration named by hand drives the plan while the detected hardware stays; the card selector; goals,
output and the frame cap (a target, apart from what was measured); a memory shortfall proposes textures and says
why, and the player may leave it; frame generation, Frame Warp and Neural Rendering are never turned on by a plan;
apply, one undo, named profiles, the refusals; and the launch check: page, file and what the start gives the
runtime agree, checked against a real start of the stand-in and against the log it would write.
"""
from __future__ import annotations

import importlib.util
import json
import os
import shutil
import sys
import tempfile
import time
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
tuning = load("cognac_tuning", os.path.join(BACKEND, "tuning.py"))
fixtures = load("cognac_fixtures", os.path.join(COGNAC, "tools", "fixtures.py"))
features = runtimes.features
machine = hardware.machine
core = common.load_core()
common.set_language("en")

OWNER = {"profile": "metro", "console": "series-s", "output": "2560x1440", "scale": "0.667", "mode": "borderless",
         "hdr": "0", "vsync": "0", "tearing": "1", "cap": "120", "pacing": "0", "upscaler": "dlss", "preset": "K",
         "sharp": "0.4", "fg": "off", "af": "16x", "controls": "mnk", "prompts": "auto", "triggers": "1", "mods": "1",
         "intro": "0", "mips": "2560", "warm": "1"}
# The mode the owner's reference PC must get (RTX 3060 12 GB, 1440p, «Качество»).
REFERENCE = {"profile": "metro", "console": "series-s", "output": "2560x1440", "scale": "0.667", "upscaler": "dlss",
             "preset": "K", "sharp": "0.4", "af": "16x", "fg": "off"}
SHIPPED = features.read_features(fixtures.PACKAGE)["features"]
LIBRARIES = ("dlss\\nvngx_dlss.dll", "fsr\\amd_fidelityfx_loader_dx12.dll")


def text_of(value) -> str:
    return json.dumps(common.localize(value), ensure_ascii=False, default=str)


class Case(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac tuning Тест ")
        self.game = fixtures.fake_game(os.path.join(self.tmp, "Игра"))
        self.count = 0
        hardware._log_cache.clear()

    def tearDown(self):
        for _ in range(40):
            shutil.rmtree(self.tmp, ignore_errors=True)
            if not os.path.exists(self.tmp):
                break
            time.sleep(0.05)

    def make(self, pc: str = "rtx3060", settings=None, declared=SHIPPED, files=LIBRARIES, **kw):
        """(ctx, root): a launcher of its own settings folder with a made-up Cognac package active and a made-up PC."""
        self.count += 1
        root = fixtures.fake_package(os.path.join(self.tmp, f"Cognac {self.count}"), features=declared,
                                     settings=settings, files=files, **kw)
        ctx = common.Context(repo=os.path.join(self.tmp, "app"), settings_dir=os.path.join(self.tmp, f"settings {self.count}"),
                             can_run=False, core=core)
        os.makedirs(ctx.repo, exist_ok=True)
        ctx.update_settings(game_dir=self.game)
        ctx.modules.update(runtimes=runtimes, hardware=hardware, tuning=tuning)
        ctx.hardware_fixture = fixtures.fixture(pc)
        records = runtimes.identify(root)
        self.assertEqual(records[0]["status"], "supported", records[0].get("problems"))
        runtimes.remember(ctx, records, "test", activate=True)
        return ctx, root

    def on_disk(self, root: str) -> dict:
        with open(os.path.join(root, "cognac-settings.json"), encoding="utf-8") as f:
            return json.load(f)


class TheReferencePc(Case):
    def test_rtx_3060_12_gb_at_1440p_quality_is_the_owner_s_mode(self):
        ctx, root = self.make("rtx3060")                      # the shipped settings: clear, 1920x1080, cap 60
        found = tuning.set_wish(ctx, {"goal": "quality", "target": "1440p"})
        plan = found["plan"]
        self.assertEqual(plan["label"], "Рекомендуется для RTX 3060 · 12 ГБ")
        self.assertEqual((plan["basis"], plan["measured_basis"], plan["by_hand"]), ("reference", True, False))
        for key, value in REFERENCE.items():
            self.assertEqual(plan["values"][key], value, key)
        self.assertEqual((plan["output"], plan["output_name"], plan["render"]), ("2560x1440", "1440p", "1712x960"))
        changed = {c["key"]: (c["old"], c["new"]) for c in plan["changes"]}
        self.assertEqual(changed["output"], ("1920x1080", "2560x1440"))
        self.assertEqual(changed["profile"], ("clear", "metro"))
        self.assertEqual(changed["mips"], ("2048", "2560"))
        self.assertNotIn("scale", changed, "0.667 already")
        for change in plan["changes"]:
            self.assertTrue(change["why"], change["key"])
            self.assertTrue(change["restart"])
            self.assertTrue(change["old_text"] and change["new_text"])
        self.assertIn("со следующего запуска", plan["restart_note"])
        # Whatever the goal, the output stays the one asked for: never 1080p, never 4K.
        for goal, scale in (("quality", "0.667"), ("balance", "0.58"), ("smooth", "0.5")):
            values = tuning.set_wish(ctx, {"goal": goal})["plan"]["values"]
            self.assertEqual((values["output"], values["scale"], values["profile"], values["fg"]),
                             ("2560x1440", scale, "metro", "off"), goal)
        tuning.set_wish(ctx, {"goal": "quality"})
        applied = tuning.apply(ctx, {"confirm": True}, force=True)
        disk = self.on_disk(root)
        for key, value in REFERENCE.items():
            self.assertEqual(disk[key], value, key)
        self.assertEqual(applied["plan"]["changes"], [], "what was applied is what the plan asks")
        self.assertEqual(applied["current"]["output"], "2560x1440")

    def test_the_owner_s_own_file_needs_no_change(self):
        ctx, root = self.make("rtx3060", settings=OWNER)
        with open(os.path.join(root, "cognac-settings.json"), "rb") as f:
            before = f.read()
        found = tuning.answer(ctx)
        self.assertEqual(found["wish"], dict(found["wish"], goal="quality", target="1440p", fps_cap=120),
                         "without a wish: the output and the cap the settings hold")
        self.assertEqual(found["plan"]["changes"], [])
        self.assertEqual({key: found["plan"]["values"][key] for key in REFERENCE}, REFERENCE)
        with self.assertRaises(common.ApiError) as nothing:
            tuning.apply(ctx, {"confirm": True}, force=True)
        self.assertEqual(nothing.exception.status, 409)
        with open(os.path.join(root, "cognac-settings.json"), "rb") as f:
            self.assertEqual(f.read(), before)
        check = tuning.launch_check(ctx)
        self.assertEqual((check["output"], check["render"]), ("2560x1440", "1712x960"))
        self.assertIn("2560×1440", check["effective"])
        self.assertIn("1712×960", check["effective"])
        self.assertEqual(check["problems"], [])


class ASizeNoRuntimeHas(Case):
    """A settings file of before may hold 1600x900: every page works with it, the file stays as it is until the player
    changes it, and the nearest size is offered with the true reason."""

    def test_every_cognac_page_works_with_it(self):
        for pc in ("rtx3060", "rtx4060", "integrated", "radeon"):
            with self.subTest(pc=pc):
                ctx, root = self.make(pc, settings=dict(OWNER, output="1600x900"))
                before = self.on_disk(root)
                plan = tuning.answer(ctx)["plan"]
                change = next(c for c in plan["changes"] if c["key"] == "output")
                self.assertEqual((change["old"], change["new"], plan["target"]), ("1600x900", "1920x1080", "1080p"))
                self.assertIn("Размера вывода 1600×900 нет ни у одного рантайма", change["why"])
                check = runtimes._ve_check(ctx)
                self.assertEqual(check["recommended"]["output"], "1920x1080")
                self.assertEqual([a["id"] for a in runtimes.notices(ctx)["alerts"] if a["when"] == "before"
                                  and a["id"].startswith("output")], ["output-unknown"])
                self.assertEqual(self.on_disk(root), before, "nothing is written for the player")

    def test_the_launch_check_and_the_first_page_do_not_promise_it(self):
        ctx, _root = self.make("rtx4060", settings=dict(OWNER, output="1600x900"))
        found = tuning.launch_check(ctx)
        row = next(r for r in found["rows"] if r["key"] == "output")
        self.assertEqual((row["start"], row["state"]), ("COGNAC_RESOLUTION=1600x900", "differs"))
        self.assertIn("Ближайший из доступных — 1920×1080", row["why"])
        self.assertIn("игра запустится со своим размером", found["effective"])
        told = runtimes.package_describe(ctx)
        self.assertEqual((told["output"], told["render"], told["summary"][2]), (None, None, "DLSS, пресет K, вывод выберет игра"))


class OtherCards(Case):
    def test_an_rtx_4060_8_gb_is_named_itself_on_every_cognac_page(self):
        for name in ("rtx4060", "rtx4060-laptop"):
            ctx, root = self.make(name, settings=OWNER)
            for wish in ({"goal": "quality", "target": "1440p"}, {"goal": "smooth", "target": "1080p"}, {"goal": "balance", "target": "4k"}):
                found = tuning.set_wish(ctx, wish)
                with self.subTest(pc=name, wish=wish):
                    model = "RTX 4060 Laptop GPU" if "laptop" in name else "RTX 4060"
                    self.assertEqual(found["plan"]["label"], f"Рекомендуется для {model} · 8 ГБ")
                    self.assertFalse(found["plan"]["measured_basis"])
                    self.assertLessEqual(int(found["plan"]["values"]["mips"]), 1536)
                    # (The list a card is picked from by hand names every model, this one's neighbours too: it is
                    # a catalogue to choose from, not something this card is told.)
                    shown = dict(found, manual=dict(found["manual"], lists=None))
                    payloads = {"tuning": shown, "check": tuning.launch_check(ctx), "pc page": runtimes._ve_check(ctx),
                                "settings": runtimes._ve_settings(ctx), "notices": runtimes.notices(ctx),
                                "state": tuning.state(ctx), "hardware": hardware.pc(ctx)}
                    for label, payload in payloads.items():
                        self.assertNotIn("3060", text_of(payload), label)
            self.assertEqual(runtimes._ve_check(ctx)["recommendation"]["label"], found["plan"]["label"])
        ctx, root = self.make("rtx4060", settings=OWNER)
        quality = tuning.set_wish(ctx, {"goal": "quality", "target": "1440p"})["plan"]
        self.assertEqual((quality["values"]["scale"], quality["values"]["mips"], quality["values"]["profile"]), ("0.58", "1536", "metro"))
        self.assertEqual({c["key"] for c in quality["changes"]}, {"scale", "mips"},
                         "the output and the cap stay; only what 8 GB asks for changes")

    def test_the_pc_page_recommends_for_the_output_the_settings_hold(self):
        ctx, root = self.make("rtx3060", settings=OWNER)
        page = runtimes._ve_check(ctx)
        self.assertEqual(page["recommendation"]["label"], "Рекомендуется для RTX 3060 · 12 ГБ")
        self.assertEqual(page["changes"], [], "the owner's 2560x1440 is not turned into 1920x1080 by a button")
        self.assertNotIn("output", page["recommended"])
        ctx, root = self.make("rtx3060")                       # the shipped 1920x1080
        page = runtimes._ve_check(ctx)
        self.assertNotIn("output", page["recommended"])
        self.assertEqual(page["recommendation"]["output_name"], "1080p")
        ctx, root = self.make("radeon", settings=OWNER)
        page = runtimes._ve_check(ctx)
        self.assertEqual(page["recommendation"]["label"], "Рекомендуется для Radeon RX 7800 XT · 16 ГБ")
        self.assertEqual(page["recommended"]["upscaler"], "fsr")
        self.assertEqual([a["id"] for a in page["alerts"]], ["upscaler-card"])
        ctx, root = self.make("unknown", settings=OWNER)
        page = runtimes._ve_check(ctx)
        self.assertEqual(page["recommendation"]["label"], "Общий осторожный профиль")
        self.assertIn("Укажите конфигурацию вручную", page["recommendation"]["prompt"])

    def test_several_adapters_and_the_card_chosen(self):
        ctx, root = self.make("rtx4060-laptop", settings=OWNER)
        found = tuning.answer(ctx)
        self.assertEqual([a["kind"] for a in found["pc"]["adapters"]], ["integrated", "discrete"])
        self.assertEqual(found["plan"]["adapter"]["model"], "RTX 4060 Laptop GPU")
        chosen = tuning.select(ctx, {"adapter": "pci-8086-46a6-16a31043-0"})
        self.assertEqual(chosen["plan"]["label"], "Рекомендуется для Iris Xe Graphics · встроенная графика")
        self.assertEqual(chosen["plan"]["values"]["upscaler"], "fsr")
        self.assertEqual(chosen["pc"]["selected_by"], "player")
        self.assertEqual(tuning.select(ctx, {"adapter": ""})["plan"]["adapter"]["model"], "RTX 4060 Laptop GPU")
        ctx, root = self.make("two-discrete", settings=OWNER)
        first = tuning.select(ctx, {"adapter": "pci-10de-2882-40f21458-0"})["plan"]
        second = tuning.select(ctx, {"adapter": "pci-10de-2504-397d1462-0"})["plan"]
        self.assertEqual((first["label"], second["label"]),
                         ("Рекомендуется для RTX 4060 · 8 ГБ", "Рекомендуется для RTX 3060 · 12 ГБ"))
        self.assertNotIn("3060", text_of(first))
        self.assertNotIn("4060", text_of(second))


class ByHand(Case):
    def test_a_configuration_named_by_hand_drives_the_plan_and_the_hardware_stays(self):
        ctx, root = self.make("rtx4060", settings=OWNER)
        found = tuning.set_manual(ctx, {"enabled": True, "card": "NVIDIA GeForce RTX 3060", "vram_gb": 12, "ram_gb": 32, "cpu": "8/16"})
        self.assertEqual(found["plan"]["label"], "Рекомендуется для RTX 3060 · 12 ГБ")
        self.assertTrue(found["plan"]["by_hand"])
        self.assertEqual(found["plan"]["adapter"]["source"], "manual")
        self.assertEqual(found["pc"]["adapter"]["model"], "RTX 4060", "the diagnostics keep the real card")
        self.assertEqual(found["pc"]["recommendation"]["label"], "Рекомендуется для RTX 4060 · 8 ГБ")
        self.assertEqual(found["manual"]["vram_gb"], 12)
        eight = tuning.set_manual(ctx, {"enabled": True, "card": "NVIDIA GeForce RTX 3060", "vram_gb": 8})
        self.assertEqual((eight["plan"]["label"], eight["plan"]["measured_basis"]), ("Рекомендуется для RTX 3060 · 8 ГБ", False))
        off = tuning.set_manual(ctx, {"enabled": False, "card": "NVIDIA GeForce RTX 3060"})
        self.assertEqual(off["plan"]["label"], "Рекомендуется для RTX 4060 · 8 ГБ")
        with self.assertRaises(common.ApiError):
            tuning.set_manual(ctx, {"enabled": True, "card": "No Such Card 9000"})

    def test_my_model_is_not_there(self):
        ctx, root = self.make("unknown", settings=OWNER)
        self.assertEqual(tuning.answer(ctx)["plan"]["basis"], "general")
        self.assertTrue(tuning.answer(ctx)["plan"]["prompt"])
        named = tuning.set_manual(ctx, {"enabled": True, "class": "rtx40", "vram_gb": 12, "ram_gb": 32})
        self.assertEqual(named["plan"]["label"], "Рекомендуется для RTX 40 · 12 ГБ")
        self.assertIsNone(named["plan"]["prompt"])
        self.assertEqual(named["plan"]["values"]["upscaler"], "dlss")
        self.assertEqual(named["plan"]["values"]["mips"], "2560")
        radeon = tuning.set_manual(ctx, {"enabled": True, "class": "radeon", "vram_gb": 8, "ram_gb": 32})
        self.assertEqual((radeon["plan"]["values"]["upscaler"], radeon["plan"]["values"]["mips"]), ("fsr", "1536"))
        inner = tuning.set_manual(ctx, {"enabled": True, "class": "integrated", "vram_gb": 16})
        self.assertIsNone(inner["plan"]["adapter"]["vram_gb"], "integrated graphics has no memory of its own")
        self.assertIn("встроенная графика", inner["plan"]["label"])
        nothing = tuning.set_manual(ctx, {"enabled": True, "class": "unknown"})
        self.assertEqual(nothing["plan"]["label"], "Общий осторожный профиль")
        lists = nothing["manual"]["lists"]
        self.assertEqual([c["value"] for c in lists["classes"]], list(machine.MANUAL_CLASSES))
        self.assertIn({"value": "1440p", "label": "1440p"}, lists["resolution"])
        self.assertTrue(all(card["vram"] for card in lists["cards"]))
        self.assertIn(32, lists["ram"])

    def test_memory_and_processor_named_by_hand(self):
        ctx, root = self.make("rtx3060", settings=OWNER)
        low = tuning.set_manual(ctx, {"enabled": True, "card": "NVIDIA GeForce RTX 3060", "ram_gb": 8, "cpu": "4/4"})
        self.assertEqual((low["plan"]["ram_gb"], low["plan"]["threads"]), (8, 4))
        text = " ".join(low["plan"]["warnings"])
        self.assertIn("ОЗУ 8 ГБ", text)
        self.assertIn("4 потоков", text)
        self.assertEqual(low["plan"]["values"]["mips"], "1024")
        self.assertEqual(low["pc"]["ram"]["installed_gb"], 32, "the detected memory is still shown")

    def test_a_memory_shortfall_proposes_textures_and_the_player_decides(self):
        ctx, root = self.make("rtx3060", settings=OWNER)
        found = tuning.set_manual(ctx, {"enabled": True, "class": "rtx40", "vram_gb": 6})
        found = tuning.set_wish(ctx, {"target": "4k"})
        change = {c["key"]: c for c in found["plan"]["changes"]}
        self.assertEqual((change["texture_detail"]["old"], change["texture_detail"]["new"]), ("0", "1"))
        self.assertIn("Видеопамяти 6 ГБ", change["texture_detail"]["why"])
        self.assertIn("не замер", change["texture_detail"]["why"])
        keys = [key for key in change if key != "texture_detail"]
        tuning.apply(ctx, {"confirm": True, "keys": keys}, force=True)
        disk = self.on_disk(root)
        self.assertNotIn("texture_detail", disk, "left as it was (full textures, no key): the player did not tick it")
        self.assertEqual(runtimes._ve_read(root)["texture_detail"], "0")
        self.assertEqual(disk["output"], "3840x2160")
        self.assertEqual([c["key"] for c in tuning.answer(ctx)["plan"]["changes"]], ["texture_detail"])


class WishesAndWhatIsMeasured(Case):
    def test_the_frame_cap_is_a_target_apart_from_what_was_measured(self):
        ctx, root = self.make("rtx3060", settings=OWNER)
        found = tuning.set_wish(ctx, {"fps_cap": 30})
        self.assertEqual((found["plan"]["values"]["cap"], found["plan"]["fps_cap"]["value"]), ("30", 30))
        self.assertIn("не результат замера", found["plan"]["fps_cap"]["text"])
        self.assertEqual((found["measured"]["available"], found["measured"]["fps"]), (False, None))
        self.assertIn("Замеров нет", found["measured"]["text"])
        self.assertEqual(tuning.set_wish(ctx, {"fps_cap": 50})["wish"]["fps_cap"], 40, "the runtime's own caps")
        ctx.modules["runner"] = type("Runner", (), {"is_running": staticmethod(lambda: False), "history": staticmethod(lambda _ctx: [
            {"when": 1.0, "scene": {"fps": 0}}, {"when": 2.0, "profile_name": "Cognac Metro", "scene": {"fps": 16.44},
                                                 "describe": {"frame_gen": 2}}])})
        measured = tuning.answer(ctx)["measured"]
        self.assertEqual((measured["available"], measured["fps"], measured["frame_generation"]), (True, 16.4, True))
        self.assertIn("16,4", measured["text"])
        self.assertIn("базовый FPS", measured["text"])
        self.assertEqual(tuning.answer(ctx)["plan"]["fps_cap"]["value"], 40, "a measurement never becomes the cap")
        with self.assertRaises(common.ApiError):
            tuning.set_wish(ctx, {"goal": "fastest"})
        with self.assertRaises(common.ApiError):
            tuning.set_wish(ctx, {"target": "8k"})

    def test_frame_generation_frame_warp_and_neural_rendering_are_never_turned_on(self):
        declared = sorted(features.FEATURES)
        ctx, root = self.make("rtx4060", settings=dict(OWNER, fg="2x"), declared=declared)
        for goal in machine.GOALS:
            for target in machine.OUTPUTS:
                plan = tuning.set_wish(ctx, {"goal": goal, "target": target})["plan"]
                self.assertEqual(plan["values"]["fg"], "off")
                for key in ("frame_warp", "neural", "fg_gen", "async_compute", "mfg_unlocker"):
                    self.assertNotIn(key, plan["values"])
        found = tuning.answer(ctx)
        change = next(c for c in found["plan"]["changes"] if c["key"] == "fg")
        self.assertIn("отдельный переключатель", change["why"])
        self.assertTrue(change["optional"])
        self.assertEqual([row["key"] for row in found["separate"]], ["fg", "fg_gen", "frame_warp", "neural"])
        bare, _root = self.make("rtx4060", settings=OWNER, declared=None)
        rows = {row["key"]: row for row in tuning.answer(bare)["separate"]}
        self.assertFalse(rows["frame_warp"]["available"])
        self.assertIn("cognac-features.json", rows["frame_warp"]["reason"])
        self.assertTrue(rows["fg"]["available"])
        self.assertTrue(next(v for v in rows["fg"]["values"] if v["value"] == "3x")["reason"])


class ApplyUndoAndProfiles(Case):
    def test_apply_keeps_one_undo(self):
        ctx, root = self.make("rtx3060")
        tuning.set_wish(ctx, {"goal": "quality", "target": "1440p", "fps_cap": 40})
        before = self.on_disk(root)
        with self.assertRaises(common.ApiError) as unconfirmed:
            tuning.apply(ctx, {})
        self.assertEqual(unconfirmed.exception.status, 400)
        with self.assertRaises(common.ApiError) as preview:
            tuning.apply(ctx, {"confirm": True})
        self.assertEqual(preview.exception.status, 409, "a page cannot write the package in preview")
        self.assertEqual(self.on_disk(root), before)
        self.assertIsNone(tuning.answer(ctx)["undo"])
        applied = tuning.apply(ctx, {"confirm": True}, force=True)
        self.assertEqual(self.on_disk(root)["output"], "2560x1440")
        undo = applied["undo"]
        self.assertEqual({c["key"] for c in undo["changes"]}, {"profile", "output", "mips", "cap"})
        self.assertTrue(tuning.state(ctx)["undo"])
        with self.assertRaises(common.ApiError):
            tuning.undo(ctx, {})
        back = tuning.undo(ctx, {"confirm": True}, force=True)
        self.assertEqual(self.on_disk(root), before | {k: v for k, v in self.on_disk(root).items() if k not in before})
        self.assertEqual({k: self.on_disk(root)[k] for k in before}, before, "every value is as it was")
        self.assertIsNone(back["undo"])
        with self.assertRaises(common.ApiError) as nothing:
            tuning.undo(ctx, {"confirm": True}, force=True)
        self.assertEqual(nothing.exception.status, 409)

    def test_an_undo_is_of_the_runtime_it_was_made_for(self):
        ctx, root = self.make("rtx3060")
        tuning.set_wish(ctx, {"target": "1440p"})
        tuning.apply(ctx, {"confirm": True}, force=True)
        other = fixtures.fake_package(os.path.join(self.tmp, "Другой Cognac"), features=SHIPPED, files=LIBRARIES)
        runtimes.remember(ctx, runtimes.identify(other), "test", activate=True)
        self.assertTrue(tuning.answer(ctx)["undo"]["other_runtime"])
        with self.assertRaises(common.ApiError) as refused:
            tuning.undo(ctx, {"confirm": True}, force=True)
        self.assertEqual(refused.exception.status, 409)
        self.assertIn("другого рантайма", refused.exception.message)

    def test_a_plan_kept_as_a_named_profile(self):
        ctx, root = self.make("rtx3060")
        tuning.set_wish(ctx, {"goal": "balance", "target": "1440p"})
        before = self.on_disk(root)
        saved = tuning.save_profile(ctx, {"name": "Мой 2К (баланс)"})
        self.assertEqual([entry["name"] for entry in saved["saved"]], ["Мой 2К (баланс)"])
        self.assertIn("1440p", saved["saved"][0]["summary"])
        self.assertEqual(self.on_disk(root), before, "keeping a profile writes nothing of the package")
        for bad in ("", "../x", "a" * 41, "x\ny"):
            with self.assertRaises(common.ApiError):
                tuning.save_profile(ctx, {"name": bad})
        tuning.set_wish(ctx, {"goal": "quality", "target": "1080p"})
        tuning.save_profile(ctx, {"name": "мой 2к (баланс)"})          # the same name in another case: replaced
        self.assertEqual(len(tuning.answer(ctx)["saved"]), 1)
        tuning.set_wish(ctx, {"goal": "balance", "target": "1440p"})
        tuning.save_profile(ctx, {"name": "Баланс"})
        with self.assertRaises(common.ApiError):
            tuning.apply_profile(ctx, {"name": "Баланс"})
        with self.assertRaises(common.ApiError) as missing:
            tuning.apply_profile(ctx, {"name": "нет", "confirm": True}, force=True)
        self.assertEqual(missing.exception.status, 404)
        applied = tuning.apply_profile(ctx, {"name": "Баланс", "confirm": True}, force=True)
        self.assertEqual((self.on_disk(root)["output"], self.on_disk(root)["scale"]), ("2560x1440", "0.58"))
        self.assertEqual(applied["skipped"], [])
        self.assertTrue(applied["undo"])
        gone = tuning.delete_profile(ctx, {"name": "Баланс", "confirm": True})
        self.assertEqual([entry["name"] for entry in gone["saved"]], ["мой 2к (баланс)"])
        fresh = common.Context(repo=ctx.repo, settings_dir=ctx.settings_dir, can_run=False, core=core)
        self.assertEqual(sorted(tuning.load(fresh)["saved"]), ["мой 2к (баланс)"], "kept in the launcher's own file")


class TheLaunchCheck(Case):
    def test_page_file_and_start_side_by_side(self):
        asked = dict(OWNER, reflex="on", texture_detail="1", shadow_blocks_fix="1", frame_warp="1", fg="4x")
        ctx, root = self.make("rtx3060", settings=asked, user_env="COGNAC_RESOLUTION=1920x1080\nCOGNAC_EVEN_PACING=1\n")
        check = tuning.launch_check(ctx)
        rows = {row["key"]: row for row in check["rows"]}
        self.assertEqual(rows["output"]["start"], "COGNAC_RESOLUTION=2560x1440")
        self.assertEqual((rows["output"]["page"], rows["output"]["file"], rows["output"]["state"]), ("2560x1440", "2560x1440", "ok"))
        self.assertEqual(rows["profile"]["start"], "tools\\presets\\settings-metro.ini")
        self.assertEqual(rows["console"]["start"], "--console series-s")
        self.assertEqual(rows["reflex"]["start"], "COGNAC_REFLEX=on")
        self.assertEqual(rows["fg"]["start"], "COGNAC_FRAME_GENERATION=4x")
        self.assertEqual(rows["fg_gen"]["start"], "COGNAC_FRAME_GENERATOR=mvfg")
        self.assertIn("shadow_soft_shadows = low", rows["shadow_blocks_fix"]["start"])
        self.assertIsNone(rows["frame_warp"]["start"], "this runtime does not declare it: said, not passed")
        self.assertEqual(rows["frame_warp"]["state"], "off")
        self.assertIsNone(rows["hdr"]["start"])
        self.assertIn("-CognacMode", check["command"])
        self.assertNotIn("-Set", check["command"])
        self.assertIn("режиме профиля", check["mode"])
        self.assertEqual(check["user_env"]["overridden"], {"COGNAC_RESOLUTION": ["1920x1080", "2560x1440"]})
        self.assertEqual(check["user_env"]["own"], {"COGNAC_EVEN_PACING": "1"})
        self.assertIsNone(check["last"])
        self.assertIn("directional_screen_space_shadow_quality = 0", check["options"])

    def test_a_value_out_of_the_list_and_a_file_that_does_not_read(self):
        ctx, root = self.make("rtx3060", settings=dict(OWNER, scale="0.67"))
        check = tuning.launch_check(ctx)
        row = next(r for r in check["rows"] if r["key"] == "scale")
        self.assertEqual((row["state"], row["file"], row["page"]), ("differs", "0.67", "0.667"))
        self.assertIsNone(check["command"])
        self.assertIn("scale=0.67", check["problems"][0]["text"])
        ctx, root = self.make("rtx3060", settings=b"{ not json")
        check = tuning.launch_check(ctx)
        self.assertIn("не читается", check["problems"][0]["text"])
        with open(os.path.join(root, "cognac-settings.json"), "rb") as f:
            self.assertEqual(f.read(), b"{ not json", "an unreadable file is left exactly as it is")

    def test_not_a_cognac_package(self):
        ctx = common.Context(repo=os.path.join(self.tmp, "app"), settings_dir=os.path.join(self.tmp, "bare"), can_run=False, core=core)
        ctx.modules.update(runtimes=runtimes, hardware=hardware, tuning=tuning)
        ctx.hardware_fixture = fixtures.fixture("rtx4060")
        found = tuning.answer(ctx)
        self.assertEqual((found["active"], found["plan"]), (False, None))
        self.assertEqual(found["pc"]["adapter"]["model"], "RTX 4060", "the hardware is shown whatever the runtime")
        self.assertFalse(tuning.launch_check(ctx)["active"])
        with self.assertRaises(common.ApiError):
            tuning.apply(ctx, {"confirm": True}, force=True)

    @unittest.skipUnless(fixtures.can_start(), "Windows PowerShell and Python's venv launcher are needed")
    def test_the_chosen_values_reach_the_runtime_through_the_launch_path(self):
        ctx, root = self.make("rtx3060", runnable=True)       # the shipped settings: clear, 1920x1080
        tuning.set_wish(ctx, {"goal": "quality", "target": "1440p"})
        page = tuning.apply(ctx, {"confirm": True}, force=True)["current"]
        disk = self.on_disk(root)
        check = tuning.launch_check(ctx)
        self.assertEqual(check["problems"], [])
        plan = runtimes.launch_plan(ctx)
        self.assertEqual(check["command"], [str(word) for word in plan["argv"]], "the check shows the very command")
        found = fixtures.run_start(plan["argv"], root, self.game)
        self.assertEqual((found["code"], found["started"]), (0, True), found["err"] or found["out"])
        env = found["env"]
        # 1. the page, the file and the runtime's environment say the same for the owner's mode
        for key, variable in (("output", "COGNAC_RESOLUTION"), ("scale", "COGNAC_UPSCALER_SCALE"), ("preset", "COGNAC_DLSS_PRESET"),
                              ("sharp", "COGNAC_SHARPENING"), ("af", "COGNAC_ANISOTROPY"), ("fg", "COGNAC_FRAME_GENERATION"),
                              ("upscaler", "COGNAC_UPSCALER")):
            self.assertEqual((page[key], disk[key], env[variable]), (REFERENCE[key],) * 3, key)
        self.assertEqual(found["argv"][1:], ["--execute", "--console", "series-s", "--", "-skipToIIS"])
        self.assertTrue(found["options"].startswith("; Cognac Metro."))
        self.assertNotIn("COGNAC_CITY_DETAIL", env)
        # 2. every row of the check is what the stand-in received
        for row in check["rows"]:
            if row["to"] and row["to"].startswith("COGNAC_"):
                got = f"{row['to']}={env[row['to']]}" if row["to"] in env else None
                self.assertEqual(row["start"], got, row["key"])
        # 3. the log the runtime writes of that session agrees with the check, variable by variable
        os.makedirs(os.path.join(root, "logs"), exist_ok=True)
        switches = " ".join(f"{name}={'<path>' if '<root>' in value else value}" for name, value in sorted(env.items())
                            if name.startswith("COGNAC_"))
        with open(os.path.join(root, "logs", "play.log"), "w", encoding="utf-8") as f:
            f.write("Cognac build   v9.9.9.9-fixture\n"
                    f"launch         --console series-s --execute 1 arguments for the title; {switches}\n"
                    "resolution     the title's output size this run: 2560x1440 from COGNAC_RESOLUTION\n"
                    "gpu            NVIDIA GeForce RTX 3060 (vendor 0x10de, device 0x2504), driver 32.0.16.1088 (NVIDIA 610.88), 12113 MB of its own memory, x\n"
                    "2026-12-15T00:00:00Z  INFO larp_gpu::dlss: upscaler: the title's first upscaler dispatch render=1712x960 upscale=2560x1440 x upscaler=\"DLSS\"\n")
        hardware._log_cache.clear()
        after = tuning.launch_check(ctx)
        last = after["last"]
        self.assertEqual((last["resolution"], last["render"], last["upscaler"], last["console"]), ("2560x1440", "1712x960", "DLSS", "series-s"))
        self.assertEqual(last["differs"], [])
        self.assertEqual(last["matches"], last["total"])
        self.assertGreaterEqual(last["total"], 12)
        self.assertEqual(tuning.answer(ctx)["pc"]["used"]["model"], "RTX 3060")
        # A setting changed since that run is named as different from what the runtime was given then.
        runtimes._ve_settings(ctx, {"sharp": "0.5"}, force=True)
        changed = tuning.launch_check(ctx)["last"]["differs"]
        self.assertEqual(changed, [{"label": "Резкость", "now": "COGNAC_SHARPENING=0.5", "then": "0.4"}])


if __name__ == "__main__":
    unittest.main()
