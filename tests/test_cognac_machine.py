#!/usr/bin/env python3
"""This PC as one account: launcher/cognac/backend/machine.py and the routes of backend/hardware.py that serve it.

    python -I tests/test_cognac_machine.py

Every PC here is TEST DATA (launcher/cognac/tools/fixtures.py: made-up answers in the shape gpu_probe.py prints), never
the hardware of the PC the test runs on: an RTX 3060 12 GB, an RTX 4060 8 GB, a laptop with an RTX 4060 and an
integrated adapter, a Radeon, an Intel Arc, a PC with integrated graphics only, an adapter nothing is known of, and
two discrete cards. Nothing is started and nothing of the PC is read: the hardware module is given a test context
with one of those PCs in place of this one.

Covered: each adapter with its own and its shared memory apart (shared memory is never video memory), integrated or
discrete, keyed by vendor:device:subsystem and its place (two cards of one model stay two); the adapter the runtime
used, read from its log, apart from the detected one ("неизвестно" without a log); the capability checks; the one
recommendation (the RTX 3060 12 GB keeps its measured reference, an RTX 4060 8 GB is told "Рекомендуется для RTX 4060 ·
8 ГБ" with values sized for 8 GB and never anything of another card's name, an unknown adapter gets the general
conservative profile and is asked for its configuration); and that the output the player has is never changed silently.
"""
from __future__ import annotations

import importlib.util
import json
import os
import shutil
import sys
import tempfile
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
hardware = load("cognac_hardware", os.path.join(BACKEND, "hardware.py"))
machine = hardware.machine
fixtures = load("cognac_fixtures", os.path.join(COGNAC, "tools", "fixtures.py"))
core = common.load_core()
common.set_language("en")

# What backend/runtimes.py cognac_info() says of an active Cognac package (made up: every library there).
RUNTIME = {"active": True, "root": r"X:\fixture\Cognac", "cache": r"X:\fixture\Cognac\cache", "name": "Cognac",
           "version": "1.4.0.0", "features": ["fg-2x", "fg-3x", "fg-mvfg", "reflex"],
           "upscalers": ["dlss", "fsr", "off"],
           "profiles": ["metro", "clear", "quality", "balanced", "performance", "stable25", "city", "classic"],
           "outputs": ["1600x900", "1920x1080", "2560x1440", "3840x2160"], "fg": ["off", "2x", "3x"],
           "files": {"dlss": True, "fsr": True, "xess": False, "streamline": False},
           "files_state": {"dlss": "ok", "fsr": "ok"}, "reflex": "off",
           "values": {"upscaler": "dlss", "output": "2560x1440", "profile": "metro"}}

# The head of a runtime log as Cognac.exe writes it (made up, in the shape of a real one).
LOG = """Cognac build   v1.4.0.0-city (release line not named by the build), commit cognac-runtime-v1.4.0.0
exe            Cognac.exe 22161920 bytes, SHA-256 00
launch         --console series-s --execute 1 arguments for the title; COGNAC_ANISOTROPY=16x COGNAC_DLSS_PRESET=K COGNAC_FRAME_GENERATION=off COGNAC_RESOLUTION=2560x1440 COGNAC_UPSCALER=dlss COGNAC_UPSCALER_SCALE=0.667
resolution     the title's output size this run: 2560x1440 from COGNAC_RESOLUTION
gpu            NVIDIA GeForce RTX 4060 (vendor 0x10de, device 0x2882), driver 32.0.16.1088 (NVIDIA 610.88), 8018 MB of its own memory, the system's budget for this process 7250 MB
dlss           DLSS: NGX core C:\\x\\_nvngx.dll, model folder X:\\fixture\\Cognac\\bin\\dlss, preset K
dlss           FSR: FidelityFX loader X:\\fixture\\Cognac\\bin\\fsr\\amd_fidelityfx_loader_dx12.dll; upscaler versions 3.1.6
dlss           DittoSR not there: no X:\\fixture\\Cognac\\bin\\dittosr\\amd_fidelityfx_dx12.dll
dlss           frame generation by DLSS not there: frame generation is not available
dlss           frame generation by FSR available: at most 1 generated to each frame of the title (2x); versions 3.1.6
dlss           frame generation by MVFG available: at most 5 generated to each frame of the title (6x)
2026-12-14T22:59:48.882913Z  INFO larp_gpu::dlss: upscaler: the title made its FidelityFX context upscaler="DLSS" flags=0x29 max_render=1712x960 max_upscale=2560x1440
2026-12-14T23:02:47.350218Z  INFO larp_gpu::dlss: upscaler: the title's first upscaler dispatch render=1712x960 upscale=2560x1440 jitter=-0 -0 upscaler="DLSS"
"""


def pc(name: str, **kw) -> dict:
    """machine.build for one made-up PC (the same call hardware.pc makes)."""
    found = fixtures.fixture(name)
    return machine.build(found["raw"], found["facts"], **kw)


def text_of(value) -> str:
    return json.dumps(common.localize(value), ensure_ascii=False, default=str)


class Adapters(unittest.TestCase):
    def test_every_adapter_windows_reports_with_its_own_and_its_shared_memory_apart(self):
        expected = {
            "rtx3060": [("RTX 3060", "nvidia", "discrete", "rtx30", 12)],
            "rtx4060": [("RTX 4060", "nvidia", "discrete", "rtx40", 8)],
            "rtx4060-laptop": [("Iris Xe Graphics", "intel", "integrated", "integrated", 0.1),
                               ("RTX 4060 Laptop GPU", "nvidia", "discrete", "rtx40", 8)],
            "radeon": [("Radeon RX 7800 XT", "amd", "discrete", "radeon", 16)],
            "arc": [("Arc A770 Graphics", "intel", "discrete", "arc", 16)],
            "integrated": [("Radeon Graphics", "amd", "integrated", "integrated", 0.5)],
            "unknown": [("Fixture Display Adapter X1", "other", "unknown", "unknown", None)],
            "two-discrete": [("RTX 4060", "nvidia", "discrete", "rtx40", 8), ("RTX 3060", "nvidia", "discrete", "rtx30", 12)],
        }
        self.assertEqual(set(expected), set(fixtures.FIXTURES))
        for name, cards in expected.items():
            with self.subTest(pc=name):
                found = pc(name)["adapters"]
                self.assertEqual([(a["model"], a["vendor"], a["kind"], a["class"], a["vram_gb"]) for a in found], cards)
                self.assertEqual(len({a["id"] for a in found}), len(found), "ids are unique on one PC")
                for a in found:
                    self.assertRegex(a["id"], r"^pci-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{8}-\d+$")
                    self.assertTrue(a["driver"])
                    self.assertTrue(a["luid"])

    def test_shared_memory_is_never_reported_as_video_memory(self):
        for name in fixtures.FIXTURES:
            found = fixtures.fixture(name)
            raw = {a["name"]: a for a in found["raw"]["dxgi"]["adapters"]}
            nvml = {d["name"]: d["memory_total_mb"] for d in (found["raw"]["nvml"].get("devices") or [])}
            for a in pc(name)["adapters"]:
                with self.subTest(pc=name, adapter=a["name"]):
                    own = nvml.get(a["name"]) or raw[a["name"]]["dedicated_vram_mb"]
                    self.assertEqual(a["vram_mb"] or 0, own)
                    self.assertEqual(a["shared_mb"], raw[a["name"]]["shared_memory_mb"])
                    self.assertEqual(a["dedicated_mb"], raw[a["name"]]["dedicated_vram_mb"])
                    if a["shared_mb"]:
                        self.assertNotEqual(a["vram_mb"], a["shared_mb"])
                        self.assertNotEqual(a["vram_mb"], (a["dedicated_mb"] or 0) + a["shared_mb"])
        # 8 GB of the system's memory behind an integrated adapter: 128 MB of its own, and that is what is said.
        iris = pc("rtx4060-laptop")["adapters"][0]
        self.assertEqual((iris["kind"], iris["dedicated_mb"], iris["shared_mb"], iris["vram_gb"]), ("integrated", 128, 8062, 0.1))
        apu = pc("integrated")["adapters"][0]
        self.assertEqual((apu["kind"], apu["vram_gb"], apu["shared_mb"]), ("integrated", 0.5, 15848))

    def test_a_software_adapter_is_not_a_card(self):
        found = pc("rtx4060")
        self.assertEqual(found["software_adapters"], ["Microsoft Basic Render Driver"])
        self.assertEqual(len(found["adapters"]), 1)
        self.assertIsNone(machine.find_adapter(machine.adapters_of(fixtures.fixture("rtx4060")["raw"]), "pci-1414-008c-00000000-0"))

    def test_two_cards_of_one_model_stay_two(self):
        found = fixtures.fixture("rtx4060")
        raw = json.loads(json.dumps(found["raw"]))
        twin = dict(raw["dxgi"]["adapters"][0], index=1, luid="00000000:0000DDDD", outputs=[])
        raw["dxgi"]["adapters"].insert(1, twin)
        raw["nvml"]["devices"].append(dict(raw["nvml"]["devices"][0], index=1))
        cards = machine.hardware_adapters(machine.adapters_of(raw, found["facts"]))
        self.assertEqual([c["id"] for c in cards], ["pci-10de-2882-40f21458-0", "pci-10de-2882-40f21458-1"])
        self.assertEqual([c["luid"] for c in cards], ["00000000:0000C3D4", "00000000:0000DDDD"])
        self.assertEqual([c["vram_gb"] for c in cards], [8, 8])
        self.assertEqual(machine.find_adapter(cards, cards[1]["id"])["luid"], "00000000:0000DDDD")
        caps = hardware.summarize_capabilities(raw, found["facts"], selected=cards[1]["id"])
        self.assertEqual([g["id"] for g in caps["gpus"]], [c["id"] for c in cards])
        self.assertEqual(caps["gpu"]["luid"], "00000000:0000DDDD", "the selected one, not the first of that name")

    def test_integrated_or_discrete_without_direct3d_s_own_answer(self):
        kind = machine.adapter_kind
        self.assertEqual(kind("Intel(R) UHD Graphics 770", "intel", 128, 16000, None, False), "integrated")
        self.assertEqual(kind("Intel(R) Arc(TM) A750 Graphics", "intel", 8192, 16000, None, False), "discrete")
        self.assertEqual(kind("Intel(R) Arc(TM) Graphics", "intel", 128, 16000, None, False), "integrated")
        self.assertEqual(kind("AMD Radeon(TM) 780M", "amd", 512, 15000, None, False), "integrated")
        self.assertEqual(kind("AMD Radeon RX 6600M", "amd", 8192, 15000, None, False), "discrete")
        self.assertEqual(kind("AMD Radeon RX Vega 11 Graphics", "amd", 2048, 15000, None, False), "integrated")
        self.assertEqual(kind("NVIDIA GeForce GTX 1650", "nvidia", 4096, 8000, None, False), "discrete")
        self.assertEqual(kind("Anything", "other", 4096, 8000, True, False), "integrated", "Direct3D 12 says UMA")
        self.assertEqual(kind("Microsoft Basic Render Driver", "other", 0, 8000, None, True), "software")

    def test_the_class_is_the_architecture_not_the_model_number(self):
        self.assertEqual(machine.gpu_class("nvidia", "NVIDIA GeForce RTX 3060", "discrete", "ada"), ("rtx40", "nvml"))
        self.assertEqual(machine.gpu_class("nvidia", "NVIDIA GeForce RTX 4060", "discrete", None), ("rtx40", "name"))
        self.assertEqual(machine.gpu_class("nvidia", "NVIDIA GeForce GTX 1660", "discrete", "turing"), ("nvidia", "name"))
        self.assertEqual(machine.gpu_class("nvidia", "NVIDIA RTX A2000", "discrete", None), ("rtx20", "name"))
        self.assertEqual(machine.gpu_class("amd", "AMD Radeon RX 7600", "discrete", None), ("radeon", "vendor"))

    def test_the_registry_s_list_while_the_probe_has_not_answered(self):
        facts = {"gpus": [{"name": "Intel(R) UHD Graphics 770", "driver": "31.0.101.5186", "vram_gb": 1.0, "vendor": "intel"},
                          {"name": "NVIDIA GeForce RTX 4060", "driver": "32.0.16.1088", "driver_nvidia": "610.88",
                           "vram_gb": 8.0, "vendor": "nvidia"}], "ram_gb": 31.8}
        found = machine.build(None, facts)
        self.assertEqual(found["source"], "registry")
        self.assertEqual([(a["id"], a["kind"], a["vram_gb"]) for a in found["adapters"]],
                         [("reg-0", "integrated", None), ("reg-1", "discrete", 8)])
        self.assertEqual(found["adapter"]["model"], "RTX 4060")
        self.assertEqual({row["id"]: row["state"] for row in found["checks"]}["d3d12"], "unknown")
        self.assertEqual(machine.build(None, None)["source"], "none")
        self.assertEqual(machine.build(None, None)["recommendation"]["basis"], "general")

    def test_the_default_is_a_discrete_card_and_the_player_s_choice_wins(self):
        laptop = pc("rtx4060-laptop")
        self.assertEqual((laptop["adapter"]["model"], laptop["selected_by"]), ("RTX 4060 Laptop GPU", "auto"))
        self.assertIn("несколько видеоадаптеров", " ".join(laptop["notes"]))
        chosen = pc("rtx4060-laptop", selected=laptop["adapters"][0]["id"])
        self.assertEqual((chosen["adapter"]["model"], chosen["selected_by"]), ("Iris Xe Graphics", "player"))
        gone = pc("rtx4060-laptop", selected="pci-ffff-ffff-00000000-0")
        self.assertEqual(gone["selected_by"], "auto", "a card that is not there any more is not a choice")


class UsedAdapter(unittest.TestCase):
    def test_the_adapter_the_runtime_used_is_read_from_its_log(self):
        log = machine.parse_log(LOG)
        self.assertEqual(log["gpu"], {"name": "NVIDIA GeForce RTX 4060", "vendor_id": 0x10DE, "device_id": 0x2882,
                                      "driver": "610.88", "driver_windows": "32.0.16.1088", "vram_mb": 8018})
        self.assertEqual((log["build"], log["console"], log["resolution"]), ("v1.4.0.0-city", "series-s", "2560x1440"))
        self.assertEqual(log["switches"]["COGNAC_UPSCALER_SCALE"], "0.667")
        self.assertEqual({k: v["available"] for k, v in log["upscalers"].items()}, {"dlss": True, "fsr": True, "dittosr": False})
        self.assertEqual({k: (v["available"], v["max"]) for k, v in log["frame_generation"].items()},
                         {"dlss": (False, None), "fsr": (True, 2), "mvfg": (True, 6)})
        self.assertEqual(log["upscaler"]["first"], {"name": "DLSS", "render": "1712x960", "upscale": "2560x1440"})
        found = pc("two-discrete", log=log, log_path=r"X:\logs\play.log", log_when=1.0)
        self.assertEqual((found["used"]["known"], found["used"]["name"]), (True, "NVIDIA GeForce RTX 4060"))
        self.assertEqual(found["used"]["matches"], ["pci-10de-2882-40f21458-0"])
        self.assertEqual(found["adapter"]["model"], "RTX 3060", "the detected default is another card")
        self.assertIn("Последний запуск шёл на другой карте", " ".join(found["notes"]))
        same = pc("two-discrete", log=log, selected="pci-10de-2882-40f21458-0")
        self.assertNotIn("другой карте", " ".join(same["notes"]))

    def test_without_a_log_it_is_unknown(self):
        found = pc("rtx4060")
        self.assertEqual((found["used"]["known"], found["used"]["text"]), (False, "неизвестно"))
        self.assertIsNone(found["log"])
        self.assertIsNone(machine.parse_log("just some text\nof another program\n"))
        headless = machine.parse_log("Cognac build   v1\nlaunch         --execute\n")
        self.assertEqual(pc("rtx4060", log=headless)["used"]["known"], False)


class Checks(unittest.TestCase):
    def states(self, name: str, runtime=RUNTIME, log=None, **kw) -> dict:
        return {row["id"]: (row["state"], row["text"]) for row in pc(name, runtime=runtime, log=log, **kw)["checks"]}

    def test_each_capability_apart_for_the_active_runtime(self):
        found = self.states("rtx4060")
        self.assertEqual({k: v[0] for k, v in found.items()},
                         {"gpu": "yes", "d3d12": "yes", "dlss": "yes", "fsr": "yes", "xess": "no", "reflex": "yes", "fg": "yes"})
        self.assertIn("нет режима XeSS", found["xess"][1])
        self.assertIn("не проверено", found["dlss"][1])
        radeon = self.states("radeon")
        self.assertEqual((radeon["dlss"][0], radeon["fsr"][0], radeon["reflex"][0]), ("no", "yes", "no"))
        self.assertIn("GeForce RTX", radeon["dlss"][1])
        unknown = self.states("unknown")
        self.assertEqual((unknown["gpu"][0], unknown["d3d12"][0]), ("yes", "unknown"))

    def test_the_last_session_s_own_word_when_it_ran_on_this_card(self):
        found = self.states("rtx4060", log=machine.parse_log(LOG))
        self.assertIn("последний запуск", found["dlss"][1])
        self.assertIn("MVFG — до 6×", found["fg"][1])
        other = self.states("rtx3060", log=machine.parse_log(LOG))
        self.assertIn("не проверено", other["dlss"][1], "a session of another card says nothing of this one")

    def test_a_missing_library_and_a_runtime_that_is_not_cognac(self):
        bare = dict(RUNTIME, files={"dlss": False, "fsr": False}, files_state={"dlss": "missing", "fsr": "missing"})
        found = self.states("rtx4060", runtime=bare)
        self.assertEqual((found["dlss"][0], found["fsr"][0]), ("no", "no"))
        self.assertIn("Компоненты", found["dlss"][1])
        other = pc("rtx4060", runtime={"active": False})["checks"]
        for row in other:
            if row["id"] not in ("gpu", "d3d12"):
                self.assertEqual((row["state"], row["state_text"], row["manual"]), ("unknown", "неизвестно", True))

    def test_no_adapter_at_all(self):
        found = machine.build({"dxgi": {"adapters": []}}, {"cpu": "x", "ram_gb": 16.0}, runtime=RUNTIME)
        self.assertEqual({row["id"]: row["state"] for row in found["checks"]}["gpu"], "no")
        self.assertIsNone(found["adapter"])
        self.assertEqual(found["recommendation"]["label"], "Общий осторожный профиль")


class Alerts(unittest.TestCase):
    def test_the_chosen_upscaler_without_its_library_is_said_before_a_start(self):
        bare = dict(RUNTIME, files={"dlss": False, "fsr": True}, files_state={"dlss": "missing", "fsr": "ok"})
        found = pc("rtx4060", runtime=bare)["alerts"]
        self.assertEqual([(a["id"], a["level"], a["when"]) for a in found], [("upscaler-missing", "bad", "before")])
        self.assertEqual(found[0]["text"], "DLSS выбран, но библиотека не установлена — игра запустится со встроенным "
                                           "масштабированием и без резкости.")
        self.assertEqual(found[0]["action"], {"page": "components", "label": "Компоненты"})
        changed = dict(RUNTIME, files_state={"dlss": "changed", "fsr": "ok"})
        self.assertEqual(pc("rtx4060", runtime=changed)["alerts"][0]["id"], "upscaler-unverified")
        self.assertEqual(pc("radeon", runtime=RUNTIME)["alerts"][0]["id"], "upscaler-card")
        self.assertEqual(pc("rtx4060", runtime=RUNTIME)["alerts"], [])
        off = dict(bare, values=dict(RUNTIME["values"], upscaler="off"))
        self.assertEqual(pc("rtx4060", runtime=off)["alerts"], [], "nothing is chosen, nothing is missing")

    def test_a_session_whose_upscaler_did_not_run_is_said_after_it(self):
        gone = machine.parse_log(LOG.replace("dlss           DLSS: NGX core", "dlss           DLSS not there: no nvngx_dlss.dll; was NGX core"))
        found = [a for a in pc("rtx4060", runtime=RUNTIME, log=gone)["alerts"] if a["when"] == "after"]
        self.assertEqual([a["id"] for a in found], ["upscaler-not-found"])
        self.assertIn("no nvngx_dlss.dll", found[0]["text"])

    def test_a_silent_upscaler_is_told_only_of_a_session_that_drew_the_world(self):
        # The first frame is upscaled minutes after the menus: a session ended there has a long log without it.
        silent = machine.parse_log("\n".join(line for line in LOG.splitlines() if "first upscaler dispatch" not in line)
                                   + "\nmenu" * 900)
        with tempfile.TemporaryDirectory() as folder:
            log = os.path.join(folder, "play.log")

            def told(draws: int | None) -> list:
                if draws is not None:
                    with open(os.path.join(folder, "frames.csv"), "w", encoding="utf-8") as f:
                        f.write("frame,t_us,interval_us,draws,prep_us\n"
                                + "".join(f"{n},{n * 33000},33000,{draws},1\n" for n in range(1, 400 + draws % 7)))
                answer = pc("rtx4060", runtime=dict(RUNTIME, root=folder), log=silent, log_path=log)
                return [(a["id"], a["level"]) for a in answer["alerts"] if a["when"] == "after"]
            self.assertEqual(told(None), [], "no frames.csv: nobody knows how far the session came")
            self.assertEqual(told(151), [], "menus only")
            self.assertEqual(told(4211), [("upscaler-no-dispatch", "warn")])
            real, machine.session_runs = machine.session_runs, lambda _root: True
            try:
                self.assertEqual(told(None), [], "the game still runs: the frame may come yet")
            finally:
                machine.session_runs = real

    def test_a_library_of_nvidia_s_own_put_in_by_the_player_is_a_note_he_can_put_away(self):
        changed = {"dlss": "changed", "fsr": "ok"}
        mark = {"state": "valid", "signer": "NVIDIA Corporation", "detail": ""}
        kind = {"machine": "x64", "dll": True, "names": {"FileVersion": "310,7,0,0"}}
        before = sys.modules.get("cognac_authenticode")
        sys.modules["cognac_authenticode"] = types.SimpleNamespace(signature=lambda _path: dict(mark), described=lambda _path: kind)
        try:
            with tempfile.TemporaryDirectory() as folder:
                path = os.path.join(folder, "bin", "dlss", "nvngx_dlss.dll")
                os.makedirs(os.path.dirname(path))

                def told(size: int) -> dict:
                    with open(path, "wb") as f:
                        f.write(b"x" * size)
                    found = pc("rtx4060", runtime=dict(RUNTIME, root=folder, files_state=changed))["alerts"]
                    self.assertEqual(len(found), 1)
                    return found[0]
                note = told(10)
                self.assertEqual((note["id"], note["level"]), ("upscaler-own", "info"))
                self.assertIn("своя библиотека DLSS 310.7.0.0 с действительной подписью NVIDIA", note["text"])
                self.assertNotEqual(told(11)["key"], note["key"], "another file is told of again")
                mark.update(signer="Somebody Else")
                self.assertEqual((told(12)["id"], told(12)["level"]), ("upscaler-unverified", "bad"))
                mark.update(signer="NVIDIA Corporation", state="invalid")
                self.assertEqual(told(13)["id"], "upscaler-unverified", "a changed file keeps the red banner")
        finally:
            if before is None:
                sys.modules.pop("cognac_authenticode", None)
            else:
                sys.modules["cognac_authenticode"] = before

    def test_the_log_of_a_session_whose_upscaler_ran_says_nothing(self):
        self.assertEqual([a for a in pc("rtx4060", runtime=RUNTIME, log=machine.parse_log(LOG))["alerts"]], [])


class Recommendation(unittest.TestCase):
    def test_the_rtx_3060_12_gb_keeps_its_measured_reference(self):
        found = pc("rtx3060", runtime=RUNTIME, target="1440p")["recommendation"]
        self.assertEqual(found["label"], "Рекомендуется для RTX 3060 · 12 ГБ")
        self.assertEqual((found["basis"], found["measured"]), ("reference", True))
        for key, value in {"profile": "metro", "console": "series-s", "output": "2560x1440", "scale": "0.667",
                           "upscaler": "dlss", "preset": "K", "sharp": "0.4", "af": "16x", "fg": "off",
                           "mips": "2560"}.items():
            self.assertEqual(found["values"][key], value, key)
        low = pc("rtx3060", runtime=RUNTIME, target="1080p")["recommendation"]
        self.assertEqual((low["values"]["output"], low["values"]["profile"], low["values"]["scale"], low["measured"]),
                         ("1920x1080", "clear", "0.667", True))
        high = pc("rtx3060", runtime=RUNTIME, target="4k")["recommendation"]
        self.assertEqual((high["values"]["output"], high["measured"]), ("3840x2160", False))
        self.assertIn("для 4K замеров нет", high["reasons"][0]["text"])

    def test_an_rtx_4060_8_gb_is_named_itself_and_sized_for_8_gb(self):
        for target, expected in (("1080p", {"output": "1920x1080", "profile": "clear", "scale": "0.667", "mips": "1536"}),
                                 ("1440p", {"output": "2560x1440", "profile": "metro", "scale": "0.58", "mips": "1536"}),
                                 ("4k", {"output": "3840x2160", "profile": "balanced", "scale": "0.5", "mips": "1024"})):
            with self.subTest(target=target):
                found = pc("rtx4060", runtime=RUNTIME, target=target)["recommendation"]
                self.assertEqual(found["label"], "Рекомендуется для RTX 4060 · 8 ГБ")
                self.assertEqual((found["basis"], found["measured"], found["vram_gb"]), ("memory", False, 8))
                for key, value in expected.items():
                    self.assertEqual(found["values"][key], value, key)
                self.assertEqual((found["values"]["upscaler"], found["values"]["fg"], found["values"]["console"]),
                                 ("dlss", "off", "series-s"))
                self.assertLess(int(found["values"]["mips"]), 2560, "not the 12 GB card's texture cache")
                self.assertIn("Замеров для этой карты нет", found["reasons"][0]["text"])

    def test_an_rtx_4060_is_never_given_anything_of_the_rtx_3060_s_name(self):
        for name in ("rtx4060", "rtx4060-laptop"):
            for target in (None, "1080p", "1440p", "4k"):
                for goal in machine.GOALS:
                    whole = pc(name, runtime=RUNTIME, target=target, log=machine.parse_log(LOG))
                    advice = machine.recommend(whole["adapter"], whole["ram"]["total_gb"], target, RUNTIME, goal=goal,
                                               display=whole["display"])
                    with self.subTest(pc=name, target=target, goal=goal):
                        self.assertNotIn("3060", text_of(whole))
                        self.assertNotIn("3060", text_of(advice))
                        self.assertNotIn("rtx3060", advice["legacy_profile"])
        # On a PC with both cards the other card is listed, and the recommendation of each is its own.
        both = pc("two-discrete", runtime=RUNTIME, selected="pci-10de-2882-40f21458-0")
        self.assertEqual(both["recommendation"]["label"], "Рекомендуется для RTX 4060 · 8 ГБ")
        for part in ("recommendation", "checks", "alerts", "adapter"):
            self.assertNotIn("3060", text_of(both[part]), part)
        other = pc("two-discrete", runtime=RUNTIME, selected="pci-10de-2504-397d1462-0")
        self.assertEqual(other["recommendation"]["label"], "Рекомендуется для RTX 3060 · 12 ГБ")
        self.assertNotIn("4060", text_of(other["recommendation"]))

    def test_other_cards_integrated_graphics_and_an_unknown_adapter(self):
        laptop = pc("rtx4060-laptop", runtime=RUNTIME)["recommendation"]
        self.assertEqual(laptop["label"], "Рекомендуется для RTX 4060 Laptop GPU · 8 ГБ")
        radeon = pc("radeon", runtime=RUNTIME, target="1440p")["recommendation"]
        self.assertEqual((radeon["label"], radeon["values"]["upscaler"], radeon["values"]["scale"], radeon["values"]["mips"]),
                         ("Рекомендуется для Radeon RX 7800 XT · 16 ГБ", "fsr", "0.667", "2560"))
        self.assertNotIn("preset", radeon["values"], "the DLSS model is not a setting of FSR")
        arc = pc("arc", runtime=RUNTIME)["recommendation"]
        self.assertEqual((arc["label"], arc["values"]["upscaler"]), ("Рекомендуется для Arc A770 Graphics · 16 ГБ", "fsr"))
        inner = pc("integrated", runtime=RUNTIME)["recommendation"]
        self.assertEqual((inner["label"], inner["values"]["profile"], inner["values"]["af"]),
                         ("Рекомендуется для Radeon Graphics · встроенная графика", "performance", "8x"))
        self.assertIn("общая память системы не считается", inner["reasons"][0]["text"])
        chosen = pc("rtx4060-laptop", runtime=RUNTIME, selected="pci-8086-46a6-16a31043-0")["recommendation"]
        self.assertEqual(chosen["label"], "Рекомендуется для Iris Xe Graphics · встроенная графика")
        unknown = pc("unknown", runtime=RUNTIME)["recommendation"]
        self.assertEqual((unknown["label"], unknown["basis"], unknown["measured"]), ("Общий осторожный профиль", "general", False))
        self.assertEqual((unknown["values"]["profile"], unknown["values"]["scale"], unknown["values"]["mips"]),
                         ("performance", "0.42", "512"))          # at the 2560x1440 the settings hold
        at_1080 = pc("unknown", runtime=RUNTIME, target="1080p")["recommendation"]["values"]
        self.assertEqual((at_1080["output"], at_1080["scale"], at_1080["texture_detail"]), ("1920x1080", "0.5", "1"))
        self.assertIn("Укажите конфигурацию вручную", unknown["prompt"])
        for name in ("rtx3060", "rtx4060", "radeon"):
            self.assertIsNone(pc(name, runtime=RUNTIME)["recommendation"]["prompt"])

    def test_the_output_the_player_has_is_never_changed_silently(self):
        # No target: the output the settings hold now (2560x1440), whatever the monitor is (the laptop's is 1080p).
        for name in ("rtx3060", "rtx4060", "rtx4060-laptop", "arc"):
            self.assertEqual(pc(name, runtime=RUNTIME)["recommendation"]["values"]["output"], "2560x1440", name)
        at_1080 = dict(RUNTIME, values=dict(RUNTIME["values"], output="1920x1080"))
        self.assertEqual(pc("rtx3060", runtime=at_1080)["recommendation"]["values"]["output"], "1920x1080")
        self.assertEqual(pc("rtx3060", runtime=at_1080, target="1440p")["recommendation"]["values"]["output"], "2560x1440")
        # Without a runtime's settings: the monitor's own size.
        self.assertEqual(pc("rtx3060")["recommendation"]["values"]["output"], "2560x1440")
        self.assertEqual(pc("arc")["recommendation"]["values"]["output"], "1920x1080")
        # A goal lowers the render scale, never the output; the reference at 1440p and "Качество" is the owner's mode.
        card = pc("rtx3060", runtime=RUNTIME)["adapter"]
        scales = {}
        for goal in machine.GOALS:
            found = machine.recommend(card, 31.9, "1440p", RUNTIME, goal=goal)
            self.assertEqual(found["values"]["output"], "2560x1440", goal)
            scales[goal] = found["values"]["scale"]
        self.assertEqual(scales, {"quality": "0.667", "balance": "0.58", "smooth": "0.5"})

    def test_a_size_no_runtime_has_gets_the_nearest_one_and_is_told(self):
        # 1600x900 stands in the launch script's list and in settings files of before; no runtime has it.
        held = dict(RUNTIME, values=dict(RUNTIME["values"], output="1600x900"))
        for name in ("rtx3060", "rtx4060", "rtx4060-laptop", "arc", "radeon"):
            for target in (None, "1600x900"):
                answer = pc(name, runtime=held, target=target)
                advice = answer["recommendation"]
                self.assertEqual((advice["output"], advice["values"]["output"]), ("1920x1080", "1920x1080"), name)
                why = next(reason["text"] for reason in advice["reasons"] if reason["key"] == "output")
                self.assertIn("Размера вывода 1600×900 нет", why)
                told = [a for a in answer["alerts"] if a["id"] == "output-unknown"]
                self.assertEqual([(a["level"], a["when"], a["action"]["page"]) for a in told], [("warn", "before", "graphics")])
                self.assertIn("Ближайший из доступных — 1920×1080", told[0]["text"])
        for output in machine.OUTPUTS.values():
            self.assertIsNone(machine.output_missing(output))
            fine = pc("rtx4060", runtime=dict(RUNTIME, values=dict(RUNTIME["values"], output=output)))
            self.assertEqual(fine["recommendation"]["output"], output, "a size there is stays the player's")
            self.assertEqual([a for a in fine["alerts"] if a["id"] == "output-unknown"], [])
        self.assertEqual(set(machine.NEAREST_OUTPUT.values()) - set(machine.OUTPUTS.values()), set())

    def test_the_frame_cap_is_a_target_not_a_measurement(self):
        card = pc("rtx4060", runtime=RUNTIME)["adapter"]
        self.assertEqual(machine.cap_for(None, 144), 60)
        self.assertEqual(machine.cap_for(50), 40)
        self.assertEqual(machine.cap_for(144), 120)
        self.assertEqual(machine.cap_for(10), 25)
        found = machine.recommend(card, 31.8, "1080p", RUNTIME, fps_cap=45, display={"refresh_hz": 60})
        self.assertEqual((found["values"]["cap"], found["fps_cap"]["value"]), ("40", 40))
        self.assertIn("не результат замера", found["fps_cap"]["text"])
        self.assertIn("неравномерно", " ".join(found["warnings"]))

    def test_little_ram_and_what_the_runtime_does_not_take(self):
        card = pc("rtx3060", runtime=RUNTIME)["adapter"]
        low = machine.recommend(card, 15.7, "1440p", RUNTIME)
        self.assertEqual((low["values"]["console"], low["values"]["mips"]), ("series-s", "1024"))
        self.assertIn("ОЗУ 16 ГБ", " ".join(low["warnings"]))
        no_metro = dict(RUNTIME, profiles=[p for p in RUNTIME["profiles"] if p != "metro"])
        found = machine.recommend(card, 31.9, "1440p", no_metro)
        self.assertEqual(found["values"]["profile"], "clear")
        fsr_only = dict(RUNTIME, upscalers=["fsr", "off"])
        self.assertEqual(machine.recommend(card, 31.9, "1440p", fsr_only)["values"]["upscaler"], "fsr")
        strict = dict(RUNTIME, choices={"profile": ["clear"], "scale": ["0.667"], "output": ["2560x1440"], "mips": ["2048"]})
        found = machine.recommend(card, 31.9, "1440p", dict(strict, profiles=["clear"]))["values"]
        self.assertEqual(found, {"profile": "clear", "output": "2560x1440", "scale": "0.667", "mips": "2048"})

    def test_the_script_runtime_s_profile_of_a_card(self):
        legacy = {name: pc(name)["recommendation"]["legacy_profile"] for name in fixtures.FIXTURES}
        self.assertEqual(legacy, {"rtx3060": "rtx3060", "rtx4060": "lite", "rtx4060-laptop": "lite", "radeon": "balanced",
                                  "arc": "balanced", "integrated": "performance", "unknown": "performance",
                                  "two-discrete": "rtx3060"})


class TheHardwareModule(unittest.TestCase):
    """backend/hardware.py with a made-up PC in place of this one (ctx.hardware_fixture)."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cognac-machine-")
        self.ctx = common.Context(repo=REPO, settings_dir=os.path.join(self.tmp, "settings"), can_run=False, core=core)
        self.routes = hardware.routes(self.ctx)

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def use(self, name: str) -> None:
        self.ctx.hardware_fixture = fixtures.fixture(name)

    def test_one_answer_for_every_page(self):
        self.use("rtx4060")
        found = self.routes[("GET", "/api/hardware/pc")]({})
        self.assertEqual(found["source"], "fixture")
        self.assertEqual(found["fixture"], {"name": "rtx4060", "title": "RTX 4060 8 ГБ", "note": fixtures.NOTE})
        self.assertEqual((found["cpu"]["name"], found["cpu"]["cores"], found["cpu"]["threads"]),
                         ("Intel(R) Core(TM) i5-13400F", 10, 16))
        self.assertEqual((found["ram"]["total_gb"], found["ram"]["installed_gb"]), (31.8, 32))
        self.assertIsNotNone(found["ram"]["free_gb"])
        self.assertEqual((found["display"]["width"], found["display"]["height"], found["display"]["refresh_hz"]), (2560, 1440, 144))
        self.assertEqual(set(found["drives"]), {"game", "cache"})
        self.assertEqual(found["drives"]["cache"]["path"], self.ctx.data_root())
        self.assertIsNotNone(found["drives"]["cache"]["free_gb"])
        self.assertEqual(found["recommendation"]["label"], "Рекомендуется для RTX 4060 · 8 ГБ")
        self.assertEqual(found["used"]["text"], "неизвестно")
        self.assertEqual(self.routes[("GET", "/api/hardware/pc")]({"refresh": "1", "target": "4k"})["recommendation"]["output"],
                         "3840x2160")
        self.assertEqual(hardware.facts(self.ctx)["cpu"], "Intel(R) Core(TM) i5-13400F")
        self.assertTrue(hardware.state(self.ctx)["ready"])

    def test_no_page_s_payload_names_another_card_to_an_rtx_4060(self):
        for name in ("rtx4060", "rtx4060-laptop"):
            self.use(name)
            for play in (True, False):
                with self.subTest(pc=name, play=play):
                    caps = hardware.capabilities(self.ctx)
                    explained = hardware.explain_for(hardware.facts(self.ctx), caps, play_build=play)
                    self.assertEqual(explained["profile"], "lite")
                    payloads = {"pc": hardware.pc(self.ctx), "capabilities": hardware._caps_answer(self.ctx),
                                "explain": explained, "state": hardware.state(self.ctx),
                                "facts": self.routes[("GET", "/api/hardware/facts")]({}),
                                "optimize": hardware.optimize(self.ctx, apply=False)}
                    for label, payload in payloads.items():
                        self.assertNotIn("3060", text_of(payload), label)
            common.set_language("ru")
            try:
                self.assertNotIn("3060", text_of({"a": hardware._caps_answer(self.ctx), "b": hardware.state(self.ctx)}))
            finally:
                common.set_language("en")

    def test_the_reference_card_is_still_told_of_its_measurements(self):
        self.use("rtx3060")
        caps = hardware.capabilities(self.ctx)
        self.assertEqual(hardware.explain_for(hardware.facts(self.ctx), caps, play_build=True)["profile"], "rtx3060-next")
        self.assertEqual(hardware.explain_for(hardware.facts(self.ctx), caps, play_build=False)["profile"], "rtx3060")
        self.assertIn("rtx3060", hardware._caps_answer(self.ctx)["names"])
        self.assertEqual(hardware.recommend(self.ctx), "rtx3060")

    def test_the_player_chooses_the_card_and_every_page_follows(self):
        self.use("two-discrete")
        select = self.routes[("POST", "/api/hardware/pc/select")]
        self.assertEqual(hardware.pc(self.ctx)["adapter"]["model"], "RTX 3060")
        self.assertEqual(hardware.capabilities(self.ctx)["gpu"]["name"], "NVIDIA GeForce RTX 3060")
        found = select({"adapter": "pci-10de-2882-40f21458-0"})
        self.assertEqual((found["adapter"]["model"], found["selected_by"]), ("RTX 4060", "player"))
        self.assertEqual(found["recommendation"]["label"], "Рекомендуется для RTX 4060 · 8 ГБ")
        self.assertEqual(hardware.capabilities(self.ctx)["gpu"]["name"], "NVIDIA GeForce RTX 4060")
        self.assertEqual(hardware.explain_for(hardware.facts(self.ctx), hardware.capabilities(self.ctx), play_build=True)["profile"],
                         "lite")
        self.assertEqual(self.ctx.read_json("tuning", {})["adapter"], "pci-10de-2882-40f21458-0")
        with self.assertRaises(common.ApiError) as caught:
            select({"adapter": "pci-0000-0000-00000000-9"})
        self.assertEqual(caught.exception.status, 404)
        with self.assertRaises(common.ApiError):
            select({"display": r"\\.\DISPLAY9"})
        self.assertEqual(select({"adapter": ""})["selected_by"], "auto")
        self.assertEqual(select({"display": r"\\.\DISPLAY1"})["display"]["selected"], True)

    def test_the_log_of_the_active_runtime(self):
        root = os.path.join(self.tmp, "Cognac")
        os.makedirs(os.path.join(root, "logs"))
        with open(os.path.join(root, "logs", "play.log"), "w", encoding="utf-8") as f:
            f.write("\x1b[2m" + LOG.replace("\n", "\x1b[0m\n"))
        self.use("two-discrete")
        self.ctx.modules["runtimes"] = type("Runtimes", (), {"cognac_info": staticmethod(lambda ctx: dict(RUNTIME, root=root))})
        found = hardware.pc(self.ctx)
        self.assertEqual((found["used"]["known"], found["used"]["model"], found["used"]["vram_gb"]), (True, "RTX 4060", 8))
        self.assertEqual(found["log"]["path"], os.path.join(root, "logs", "play.log"))
        self.assertEqual(found["log"]["upscaler"]["first"]["render"], "1712x960")
        self.assertEqual(found["runtime"]["root"], root)
        self.assertEqual(found["drives"]["cache"]["path"], RUNTIME["cache"])

    def test_the_last_line_of_a_feature_is_its_final_state(self):
        # Cognac Next writes a line of its own for Frame Warp and for Neural Rendering, and more as the session
        # goes on: the last one of each name is how it ended.
        head = ("Cognac build   v0.7.4.1-next\n"
                "frame warp     available: asked for: nvngx_latewarp.dll found in bin\\dlss\n"
                "neural         not there: switched off\n")
        asked = machine.parse_log(head)
        self.assertEqual(asked["feature_states"], {
            "frame-warp": {"state": "asked", "text": "available: asked for: nvngx_latewarp.dll found in bin\\dlss"},
            "neural-rendering": {"state": "off", "text": "not there: switched off"}})
        later = machine.parse_log(head + "frame warp     available: initialised: 2560x1440\n"
                                         "2026-12-15T00:00:01Z  INFO x: y\nframe warp     available: working: first frame warped\n")
        self.assertEqual((later["feature_states"]["frame-warp"]["state"], later["features"]["frame-warp"]),
                         ("working", "available: working: first frame warped"))
        refused = machine.parse_log("Cognac build   v0.7.4.1-next\n"
                                    "frame warp     not there: refused: asked for, but nvngx_latewarp.dll not found (place in dlss/ or streamline/)\n"
                                    "neural         not there: switched off\n")
        self.assertEqual(refused["feature_states"]["frame-warp"]["state"], "refused")
        runtime = dict(RUNTIME, values=dict(RUNTIME["values"], upscaler="off"))
        said = machine.alerts(None, runtime, refused)
        self.assertEqual([(a["id"], a["level"], a["when"]) for a in said], [("frame-warp-refused", "warn", "after")])
        self.assertIn("Reflex 2 Frame Warp", said[0]["text"])
        self.assertIn("nvngx_latewarp.dll not found", said[0]["text"])
        self.assertEqual(said[0]["action"]["page"], "components")
        # "switched off" is how a feature nobody asked for is written: no fault, nothing is said.
        self.assertEqual(machine.alerts(None, runtime, asked), [])
        self.assertEqual(machine.alerts(None, runtime, later), [])
        self.assertEqual(machine.parse_log("Cognac build   v1\nframe warp     something new\n")["feature_states"]["frame-warp"]["state"], "other")


if __name__ == "__main__":
    unittest.main()
