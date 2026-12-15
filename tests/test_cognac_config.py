"""Cognac Launcher: graphics options, profiles and the play command line (launcher/cognac/backend/config.py).

    python -I tests/test_cognac_config.py -v

No game data and no GPU: the command lines are built against a made-up checkout in the temp folder (an empty
nvngx_dlss.dll, a built-with.txt), this PC's card is made up where it matters, and the real scripts/play-d3d12.ps1
runs only with -DryRun on an empty stand-in for the game's executable (it prints its settings and starts nothing).
"""
from __future__ import annotations

import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
BACKEND = ROOT / "launcher" / "cognac" / "backend"
POWERSHELL = shutil.which("powershell.exe") or shutil.which("pwsh")


def _load(name: str, path: Path):
    module = sys.modules.get(name)
    if module is not None and Path(getattr(module, "__file__", "")).resolve() == path.resolve():
        return module
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


common = _load("cognac_common", BACKEND / "common.py")
config = _load("cognac_config", BACKEND / "config.py")
ApiError = common.ApiError


def facts_with(card: str, ram_gb: float = 31.9) -> dict:
    return {"gpus": [{"name": card, "driver": "32.0.15.7680"}], "ram_gb": ram_gb, "cpu": "test", "threads": 16}


RTX3060 = facts_with("NVIDIA GeForce RTX 3060")
RTX4070 = facts_with("NVIDIA GeForce RTX 4070")
RX6800 = facts_with("AMD Radeon RX 6800")
RAM32 = {"ram_total_mb": 32658, "ram_free_mb": 16000, "commit_limit_mb": 60000, "commit_free_mb": 40000}
RAM64 = {"ram_total_mb": 65316, "ram_free_mb": 40000, "commit_limit_mb": 90000, "commit_free_mb": 70000}


def make_repo(root: Path, dlss: bool = True, built: str | None = "diagnostics,dlss,mimalloc", play: bool = False,
              streamline: bool = False, amd: bool = False, switches: tuple = ()) -> Path:
    """A made-up checkout with only the files config.py looks at (all empty or a line long)."""
    repo = root / "repo"
    (repo / "scripts").mkdir(parents=True, exist_ok=True)
    d3d12 = repo / "d3d12"
    if dlss:
        rel = d3d12 / "nvidia-sdk" / "DLSS" / "lib" / "Windows_x86_64" / "rel"
        rel.mkdir(parents=True, exist_ok=True)
        (rel / "nvngx_dlss.dll").touch()
    if built is not None:
        (d3d12 / "target" / "diag").mkdir(parents=True, exist_ok=True)
        (d3d12 / "target" / "diag" / "built-with.txt").write_text(built + "\n", encoding="utf-8", newline="\n")
    if play:
        (d3d12 / "target" / "play").mkdir(parents=True, exist_ok=True)
        (d3d12 / "target" / "play" / "leonida.exe").touch()
        (d3d12 / "target" / "play" / "built-with.txt").write_text("dlss\n", encoding="utf-8", newline="\n")
    if streamline:
        (d3d12 / "nvidia-sdk" / "Streamline" / "bin" / "x64").mkdir(parents=True, exist_ok=True)
        (d3d12 / "nvidia-sdk" / "Streamline" / "bin" / "x64" / "sl.interposer.dll").touch()
    if amd:
        folder = d3d12 / "amd-sdk" / "FidelityFX" / "bin"
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "amd_fidelityfx_loader_dx12.dll").touch()
        (folder / "amd_fidelityfx_framegeneration_dx12.dll").touch()
    if switches:
        (d3d12 / "docs").mkdir(parents=True, exist_ok=True)
        rows = "".join(f"| `{name}` | off unless set |  |  |  | `x.rs` | Test row for {name}. |\n" for name in switches)
        (d3d12 / "docs" / "switches.md").write_text("| Switch | Default |\n| --- | --- |\n" + rows, encoding="utf-8",
                                                     newline="\n")
    return repo


class Base(unittest.TestCase):
    """A context of its own in the temp folder: a settings folder, a game folder, a made-up checkout."""

    repo_options: dict = {}
    facts: dict | None = RTX3060
    ram: dict = RAM32

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="cognac-config-"))
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        self.repo = make_repo(self.tmp, **self.repo_options)
        self.game = self.tmp / "game"
        self.game.mkdir()
        self.ctx = common.Context(repo=str(self.repo), settings_dir=str(self.tmp / "settings"), can_run=False)
        self.ctx.modules["config"] = config
        self.ctx.update_settings(game_dir=str(self.game))
        config.remember_facts(self.ctx, self.facts)
        patcher = mock.patch.object(config.common, "memory_status", return_value=self.ram)
        patcher.start()
        self.addCleanup(patcher.stop)

    def head(self) -> list[str]:
        return ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                os.path.join(str(self.repo), "scripts", "play-d3d12.ps1"), "-Game", str(self.game),
                "-Data", os.path.join(str(self.tmp / "settings"), "data")]

    def set(self, option, value, **extra):
        return config.set_option(self.ctx, option, value, **extra)


# ---------------------------------------------------------------- the schema

class SchemaTests(unittest.TestCase):
    def test_ids_are_unique_and_groups_known(self):
        ids = [option["id"] for option in config.OPTIONS]
        self.assertEqual(len(ids), len(set(ids)))
        groups = {group["id"] for group in config.GROUPS}
        for option in config.OPTIONS:
            self.assertIn(option["group"], groups, option["id"])
            self.assertTrue(option["label"].strip(), option["id"])
            self.assertIn(option["kind"], ("choice", "toggle", "slider", "info", "unavailable"), option["id"])
            if option["kind"] == "unavailable":
                self.assertTrue(option.get("reason"), option["id"])
            elif option["kind"] != "info":
                self.assertTrue(option["applies"], option["id"])

    def test_every_default_is_a_valid_value(self):
        for option in config.OPTIONS:
            kind = option["kind"]
            if kind == "choice":
                values = [item["value"] for item in option["values"]]
                self.assertEqual(len(values), len({json.dumps(v) for v in values}), option["id"])
                self.assertTrue(any(config._same(option["default"], v) for v in values), option["id"])
            elif kind == "toggle":
                self.assertIsInstance(option["default"], bool, option["id"])
            elif kind == "slider":
                lo, hi, step = option["min"], option["max"], option["step"]
                self.assertLessEqual(lo, option["default"])
                self.assertLessEqual(option["default"], hi)
                self.assertEqual(config._canon(option, option["default"]), option["default"], option["id"])
                self.assertGreater(step, 0)
            if kind in ("choice", "toggle", "slider"):
                self.assertEqual(config._canon(option, option["default"]), option["default"], option["id"])

    def test_profiles_hold_valid_values_and_the_briefs_sets(self):
        for profile in config.PROFILES:
            if profile["id"] == "custom":
                continue
            options = config.profile_options(profile["id"])
            for key, value in options.items():
                self.assertEqual(config._canon(config.OPTIONS_BY_ID[key], value), value, (profile["id"], key))
            # Every profile: Series S, DLSS quality, cap 30, sharpening 0.4, anisotropy 16, no rays, no generation.
            # (The anisotropy is "Как в наборе": each named set writes 16 itself, so no -Anisotropy is passed.)
            self.assertEqual((options["console"], options["upscaler"], options["dlss_mode"]),
                             ("series-s", "dlss", "quality"), profile["id"])
            # The cap is 30 but in the RTX-optimized profile, which is Play-VIctory.cmd's start: 40 (25 in cutscenes).
            cap = 40 if profile["id"] == "rtx3060-next" else 30
            self.assertEqual((options["fps_cap"], options["sharpen"], options["anisotropy"]), (cap, 0.4, "set"))
            self.assertEqual(config.anisotropy_written(options), 16, profile["id"])
            self.assertIsNone(config.anisotropy_arg(options), profile["id"])
            self.assertFalse(options["ray_tracing"] or options["dlss_fg"] or options["fsr_fg"])
        sets = {p["id"]: config.profile_options(p["id"])["title_graphics"] for p in config.PROFILES
                if p["id"] != "custom"}
        self.assertEqual(sets, {"performance": "performance", "lite": "lite", "balanced": "balanced",
                                "quality": "quality", "ultra": "quality", "rtx3060": "balanced",
                                "rtx3060-next": "balanced"})
        self.assertTrue(config.profile_options("rtx3060")["fullscreen"])
        self.assertEqual(config.profile_options("rtx3060-next")["cutscene_cap"], 25)

    def test_the_schema_is_json_and_names_every_profile(self):
        schema = config.schema()
        json.loads(common.to_json(schema))
        self.assertEqual([p["id"] for p in schema["profiles"]],
                         ["performance", "lite", "balanced", "quality", "ultra", "rtx3060", "rtx3060-next", "custom"])
        for profile in schema["profiles"][:-1]:
            self.assertTrue(profile["summary"])
            self.assertTrue(profile["tier"])
        self.assertEqual(schema["profiles"][6]["preset"], "rtx3060-next")

    def test_numbers_are_written_as_the_scripts_take_them(self):
        self.assertEqual([config._num_text(v) for v in (0.4, 1.0, 0.0, -0.5, 0.85, 16, True, 0.6667)],
                         ["0.4", "1", "0", "-0.5", "0.85", "16", "true", "0.6667"])
        self.assertEqual(config._num_text(-0.25, comma=True), "−0.25")


# ---------------------------------------------------------------- the command line

class CommandTests(Base):
    def expected(self, title: str, *, cap: str = "30", extra: tuple = ()) -> list[str]:
        return self.head() + ["-SeriesS", "-Dlss", "quality", "-Stable", "-QuietLog", "-NoFrameGen", "-FpsCap", cap,
                              "-Sharpen", "0.4", "-TitleGraphics", title, *extra,
                              "-Fullscreen", "-PresentScale", "fit"]

    def test_every_profile_gives_its_explicit_switches(self):
        for pid, title in (("performance", "performance"), ("lite", "lite"), ("balanced", "balanced"),
                           ("quality", "quality"), ("rtx3060", "balanced")):
            config.choose_profile(self.ctx, pid)
            self.assertEqual(config.play_command(self.ctx), self.expected(title), pid)
            self.assertEqual(config.describe(self.ctx)["profile_id"], pid)

    def test_no_preset_ever_and_the_steady_switches_always(self):
        argv = config.play_command(self.ctx)
        self.assertNotIn("-Preset", argv)
        for switch in ("-Stable", "-QuietLog", "-NoFrameGen", "-FpsCap", "-Sharpen", "-TitleGraphics"):
            self.assertIn(switch, argv)

    def test_the_first_profile_is_the_one_made_for_this_card(self):
        # The one recommendation of the launcher (hardware.recommend_for): the card's own profile, else performance.
        self.assertEqual(config.describe(self.ctx)["profile_id"], "rtx3060")
        config.remember_facts(self.ctx, RTX4070)
        self.assertEqual(config.describe(self.ctx)["profile_id"], "performance")
        config.remember_facts(self.ctx, None)       # the card not known yet
        self.assertEqual(config.describe(self.ctx)["profile_id"], "performance")

    def test_the_anisotropy_is_passed_only_where_it_changes_the_file(self):
        config.choose_profile(self.ctx, "balanced")
        self.assertNotIn("-Anisotropy", config.play_command(self.ctx))
        self.assertEqual(config.describe(self.ctx)["anisotropy"], 16)
        self.set("anisotropy", 16)              # what the set writes anyway: nothing to pass
        self.assertNotIn("-Anisotropy", config.play_command(self.ctx))
        self.set("anisotropy", 8)
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-Anisotropy") + 1], "8")
        # "Не трогать файл" and "Исходный файл игры" with "Как в наборе": nothing is written over the file.
        for title in ("keep", "original"):
            self.set("title_graphics", title)
            self.set("anisotropy", "set")
            argv = config.play_command(self.ctx)
            self.assertNotIn("-Anisotropy", argv, title)
            self.assertNotIn("-TitleSet", argv, title)
            described = config.describe(self.ctx)
            self.assertIsNone(described["anisotropy"], title)
            self.assertIsNone(described["anisotropy_arg"], title)
            self.assertIn("as in", described["anisotropy_text"], title)
            av = config.full_state(self.ctx)["availability"]["anisotropy"]
            self.assertIsNone(av["set_value"], title)
            # A value picked on purpose is written even then.
            self.set("anisotropy", 16)
            argv = config.play_command(self.ctx)
            self.assertEqual(argv[argv.index("-Anisotropy") + 1], "16", title)
        self.set("anisotropy", 0)
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-Anisotropy") + 1], "0")
        self.assertNotIn('As in the game', [v["label"] for v in config.OPTIONS_BY_ID["anisotropy"]["values"]])

    def test_the_title_file_back_to_its_first_values(self):
        config.choose_profile(self.ctx, "performance")
        self.set("lod_scale", 0.5)
        self.set("anisotropy", 8)
        self.set("motion_blur", True)
        state = config.restore_title_file(self.ctx)
        self.assertEqual(state["profile"], "custom")
        options = state["options"]
        self.assertEqual((options["title_graphics"], options["anisotropy"], options["motion_blur"]),
                         ("original", "set", False))
        self.assertTrue(all(options[key] == "set" for key in config.TITLE_KEY_OPTIONS))
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-TitleGraphics") + 1], "original")
        for left_out in ("-Anisotropy", "-TitleSet", "-MotionBlur"):
            self.assertNotIn(left_out, argv)

    def test_preparing_only_leaves_out_what_belongs_to_a_run(self):
        for option in ("capture", "measure", "full_log"):
            self.set(option, True)
        self.set("precompile", False)
        argv = config.play_command(self.ctx, prepare_only=True)
        self.assertEqual(argv[-1], "-PrepareOnly")
        for left_out in ("-Capture", "-Measure", "-NoPrecompile"):
            self.assertNotIn(left_out, argv)
        self.assertIn("-Log", argv)
        run = config.play_command(self.ctx)
        for switch in ("-Capture", "-Measure", "-NoPrecompile", "-Log"):
            self.assertIn(switch, run)
        self.assertNotIn("-QuietLog", run)

    def test_no_game_folder_is_a_message_not_a_command(self):
        self.ctx.update_settings(game_dir="")
        with self.assertRaises(ApiError) as caught:
            config.play_command(self.ctx)
        self.assertEqual(caught.exception.status, 409)
        self.assertIn("game_scarlett_master.exe", caught.exception.message)
        self.assertIsNone(config.full_state(self.ctx)["command"]["argv"])

    def test_title_keys_go_only_where_they_differ_from_the_set(self):
        config.choose_profile(self.ctx, "performance")
        self.set("lod_scale", 0.6)          # performance's own: nothing to write
        self.assertNotIn("-TitleSet", config.play_command(self.ctx))
        self.set("lod_scale", 0.5)
        self.set("grass_lod", 0.3)          # performance's own
        self.set("long_shadows", False)     # performance does not name it: always written
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-TitleSet") + 1], "lodScale=0.5;shadowLongShadows=false")
        self.set("title_graphics", "keep")  # no set: every explicit key is written
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-TitleSet") + 1], "lodScale=0.5;grassLod=0.3;shadowLongShadows=false")
        self.set("motion_blur", True)
        argv = config.play_command(self.ctx)
        self.assertIn("-MotionBlur", argv)
        self.assertTrue(argv[argv.index("-TitleSet") + 1].endswith(";motionBlur=true"))

    def test_more_text_only_for_values_off_the_runtimes_defaults(self):
        self.set("ambient", 0.8)
        self.assertNotIn("-MoreText", config.play_command(self.ctx))
        self.set("ambient", 0.95)
        self.set("ambient_floor", 0.2)
        self.set("tearing", True)
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-MoreText") + 1],
                         "LEONIDA_AMBIENT=0.95;LEONIDA_AMBIENT_FLOOR=0.2;LEONIDA_TEARING=1")
        # With the rays on the stand-in is off: its values are not passed (and cannot be set).
        self.set("ray_tracing", True, confirmed=True)
        argv = config.play_command(self.ctx)
        self.assertIn("-RayTracing", argv)
        self.assertEqual(argv[argv.index("-MoreText") + 1], "LEONIDA_TEARING=1")
        with self.assertRaises(ApiError):
            self.set("ambient", 1.0)

    def test_other_modules_values_join_the_one_more_text(self):
        class Controls:
            @staticmethod
            def more_text(_ctx):
                return {"LEONIDA_MOUSE_SENSITIVITY": "1.5", "LEONIDA_KBM_REMAP": "N:D,D:None", "bad name": "1",
                        "LEONIDA_X": "a;b"}

        self.ctx.modules["controls"] = Controls()
        self.set("tearing", True)
        argv = config.play_command(self.ctx)
        self.assertEqual(argv.count("-MoreText"), 1)
        self.assertEqual(argv[argv.index("-MoreText") + 1],
                         "LEONIDA_TEARING=1;LEONIDA_MOUSE_SENSITIVITY=1.5;LEONIDA_KBM_REMAP=N:D,D:None")

    def test_series_x_paths(self):
        state = self.set("console", "series-x")
        self.assertEqual(state["options"]["upscaler"], "title")     # its working picture, said to the page
        self.assertEqual([a["id"] for a in state["adjusted"]], ["upscaler"])
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-SeriesX"):argv.index("-Stable")], ["-SeriesX", "-NoDlss", "-Lowest", "1080"])
        described = config.describe(self.ctx)
        self.assertEqual((described["output"], described["render"], described["render_min"], described["upscaler"]),
                         ([2560, 1440], [2560, 1440], [1920, 1080], "title"))
        self.assertTrue(described["dynamic_resolution"])
        self.set("dynamic_resolution", False)
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-SeriesX"):argv.index("-Stable")],
                         ["-SeriesX", "-NoDlss", "-Resolution", "1440"])
        self.set("upscaler", "dlss")
        self.set("dlss_mode", "performance")
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-SeriesX"):argv.index("-Stable")], ["-SeriesX", "-Dlss", "performance"])
        described = config.describe(self.ctx)
        self.assertEqual((described["output"], described["render"], described["upscaler"]),
                         ([3840, 2160], [1920, 1080], "dlss-performance"))
        self.assertTrue(any("not lit" in w for w in described["warnings"]))
        # Back to Series S: its one DLSS mode.
        state = self.set("console", "series-s")
        self.assertEqual(state["options"]["dlss_mode"], "quality")
        self.assertIn("-Dlss", config.play_command(self.ctx))

    def test_the_command_line_to_paste(self):
        self.set("lod_scale", 0.5)
        self.set("grass_lod", 0.4)
        line = config.ps_line(config.play_command(self.ctx))
        self.assertIn("-TitleSet 'lodScale=0.5;grassLod=0.4'", line)
        self.assertEqual(config.ps_line(["-Game", "C:\\Games\\It's here"]), "-Game 'C:\\Games\\It''s here'")


# ---------------------------------------------------------------- validation, profiles and "custom"

class OptionTests(Base):
    def test_unknown_and_wrong_values_are_refused_in_russian(self):
        cases = [("nope", 1, 404), ("sharpen", 1.5, 400), ("sharpen", "много", 400), ("fps_cap", 33, 400),
                 ("fullscreen", "yes", 400), ("output_resolution", "4K", 400), ("hdr", True, 400),
                 ("title_graphics", "ultra", 400), ("anisotropy", "16", 400)]
        for option, value, status in cases:
            with self.assertRaises(ApiError, msg=option) as caught:
                self.set(option, value)
            self.assertEqual(caught.exception.status, status, option)
            self.assertRegex(caught.exception.message, "[A-Za-z]{3}", option)

    def test_series_s_takes_dlss_quality_only(self):
        with self.assertRaises(ApiError) as caught:
            self.set("dlss_mode", "balanced")
        self.assertEqual(caught.exception.status, 409)
        self.assertIn("1280×720", caught.exception.message)
        with self.assertRaises(ApiError):
            self.set("upscaler", "title")
        with self.assertRaises(ApiError):
            self.set("dynamic_resolution", False)

    def test_ray_tracing_needs_the_confirmation(self):
        with self.assertRaises(ApiError) as caught:
            self.set("ray_tracing", True)
        self.assertEqual(caught.exception.status, 409)
        self.assertTrue(self.set("ray_tracing", True, confirmed=True)["options"]["ray_tracing"])
        self.assertFalse(self.set("ray_tracing", False)["options"]["ray_tracing"])

    def test_sliders_snap_to_their_step(self):
        self.assertEqual(self.set("sharpen", 0.43)["options"]["sharpen"], 0.45)
        self.assertEqual(self.set("sharpen", "0,2")["options"]["sharpen"], 0.2)

    def test_a_change_makes_the_profile_custom_and_custom_is_remembered(self):
        config.choose_profile(self.ctx, "performance")
        state = self.set("sharpen", 0.3)
        self.assertEqual(state["profile"], "custom")
        self.assertEqual(state["options"]["title_graphics"], "performance")
        config.choose_profile(self.ctx, "quality")
        self.assertEqual(config.describe(self.ctx)["sharpen"], 0.4)
        state = config.choose_profile(self.ctx, "custom")
        self.assertEqual((state["options"]["sharpen"], state["options"]["title_graphics"]), (0.3, "performance"))
        # Stored as the brief says, UTF-8 with "\n".
        raw = (self.tmp / "settings" / "config.json").read_bytes()
        self.assertNotIn(b"\r\n", raw)
        stored = json.loads(raw.decode("utf-8"))
        self.assertEqual(stored["profile"], "custom")
        self.assertEqual(stored["custom"]["sharpen"], 0.3)

    def test_the_rtx3060_profile_keeps_its_own_frame_caps(self):
        config.choose_profile(self.ctx, "rtx3060")
        for cap in (20, 0, 30):
            state = self.set("fps_cap", cap)
            self.assertEqual(state["profile"], "rtx3060", cap)
        self.set("fps_cap", 20)
        config.choose_profile(self.ctx, "balanced")
        self.assertEqual(config.describe(self.ctx)["fps_cap"], 30)
        self.assertEqual(config.choose_profile(self.ctx, "rtx3060")["options"]["fps_cap"], 20)
        self.assertEqual(self.set("fps_cap", 40)["profile"], "custom")

    def test_diagnostics_are_not_part_of_a_profile(self):
        config.choose_profile(self.ctx, "lite")
        self.assertEqual(self.set("full_log", True)["profile"], "lite")
        self.assertTrue(config.choose_profile(self.ctx, "quality")["options"]["full_log"])

    def test_reset_goes_back_to_the_card_s_profile(self):
        config.choose_profile(self.ctx, "quality")
        self.set("capture", True)
        state = config.reset(self.ctx)
        self.assertEqual(state["profile"], "rtx3060")
        self.assertFalse(state["options"]["capture"])
        self.assertIsNone(state["custom"])
        # Another card: the recommended profile is "Производительность", as the Play and Monitor pages say.
        config.remember_facts(self.ctx, RTX4070)
        self.assertEqual(config.reset(self.ctx)["profile"], "performance")

    def test_the_reset_route_needs_the_confirmation(self):
        config.choose_profile(self.ctx, "quality")
        reset = config.routes(self.ctx)[("POST", "/api/config/reset")]
        with self.assertRaises(ApiError) as caught:
            reset({})
        self.assertEqual(caught.exception.status, 400)
        self.assertEqual(config.describe(self.ctx)["profile_id"], "quality")
        self.assertEqual(reset({"confirm": True})["profile"], "rtx3060")

    def test_a_short_run_is_not_a_profile_s_measurement(self):
        long_run = {"fps_average": 21.4, "fps_median": 23.0, "fps_1_percent_low": 7.5, "frames": 2000,
                    "seconds": 95.0}
        short_run = {"fps_average": 9.0, "fps_median": 12.0, "frames": 40, "seconds": 6.0}

        class Runner:
            entries: list = []

            @staticmethod
            def history(_ctx):
                return Runner.entries

        self.ctx.modules["runner"] = Runner
        Runner.entries = [{"when": 1000.0, "profile_id": "performance", "scene": long_run},
                          {"when": 2000.0, "profile_id": "performance", "scene": short_run}]
        measured = config.measured(self.ctx)
        self.assertEqual(measured["performance"]["scene"]["fps_average"], 21.4, "the newest qualifying run")
        Runner.entries = [{"when": 2000.0, "profile_id": "lite", "scene": short_run}]
        self.assertNotIn("lite", config.measured(self.ctx))

    def test_a_stale_file_is_read_as_far_as_it_is_valid(self):
        (self.tmp / "settings" / "config.json").write_text(json.dumps({
            "profile": "custom", "options": {"sharpen": 7, "fps_cap": 20, "console": "ps5", "zzz": 1}}),
            encoding="utf-8")
        state = config.full_state(self.ctx)
        self.assertEqual((state["profile"], state["options"]["fps_cap"], state["options"]["sharpen"],
                          state["options"]["console"]), ("custom", 20, 0.4, "series-s"))

    def test_the_routes(self):
        routes = config.routes(self.ctx)
        for key in (("GET", "/api/config/schema"), ("GET", "/api/config/state"), ("POST", "/api/config/profile"),
                    ("POST", "/api/config/option"), ("POST", "/api/config/reset"), ("GET", "/api/config/command")):
            self.assertIn(key, routes)
        state = routes[("POST", "/api/config/option")]({"id": "fps_cap", "value": 20})
        self.assertEqual(state["options"]["fps_cap"], 20)
        command = routes[("GET", "/api/config/command")]({})
        self.assertEqual(command["argv"], config.play_command(self.ctx))
        self.assertIn("-FpsCap 20", command["line"])
        preview = routes[("GET", "/api/config/command")]({"dry": "1"})
        self.assertTrue(preview["preview"])
        self.assertEqual(preview["would_run"][-1], "-DryRun")
        self.assertEqual(set(config.state(self.ctx)), {"profile", "profile_name", "custom", "summary", "describe",
                                                       "updated"})


# ---------------------------------------------------------------- availability from this PC's facts

class AvailabilityTests(Base):
    def availability(self, facts, ram=RAM32, **repo):
        if repo:
            shutil.rmtree(self.repo)
            self.repo = make_repo(self.tmp, **repo)
            self.ctx.repo = str(self.repo)
        config.remember_facts(self.ctx, facts)
        with mock.patch.object(config.common, "memory_status", return_value=ram):
            return config.full_state(self.ctx)

    def test_rtx_3060(self):
        state = self.availability(RTX3060)
        self.assertEqual(state["recommended"], "rtx3060")
        self.assertTrue(state["availability"]["upscaler"]["available"])
        self.assertIsNone(state["availability"]["upscaler"]["values"][0])
        self.assertEqual(state["describe"]["upscaler"], "dlss-quality")
        self.assertFalse(state["availability"]["dlss_fg"]["available"])
        self.assertIn("RTX 40/50 is needed", state["availability"]["dlss_fg"]["reason"])
        self.assertIn("no AMD files", state["availability"]["fsr_fg"]["reason"])
        for always in ("hdr", "fsr", "exclusive_fullscreen", "resolution_list"):
            self.assertFalse(state["availability"][always]["available"])
            self.assertTrue(state["availability"][always]["reason"])

    def test_the_8_gb_rtx_3060_gets_no_profile_made_for_12_gb(self):
        # As hardware.recommend: the RTX 3060 profile is made for the 12 GB card; the 8 GB one starts from
        # "Производительность", as every other card does.
        small = {"gpus": [{"name": "NVIDIA GeForce RTX 3060", "driver": "32.0.15.7680", "vram_gb": 8.0}],
                 "ram_gb": 31.9, "cpu": "test", "threads": 16}
        state = self.availability(small)
        self.assertEqual(state["recommended"], "performance")
        self.assertTrue(state["recommended_reason"])
        big = dict(small, gpus=[dict(small["gpus"][0], vram_gb=12.0)])
        self.assertEqual(self.availability(big)["recommended"], "rtx3060")

    def test_a_profile_made_for_one_card_is_not_shown_to_another(self):
        self.assertEqual(self.availability(RTX3060)["hidden_profiles"], [])
        other = self.availability(RTX4070)
        self.assertEqual(other["hidden_profiles"], ["rtx3060", "rtx3060-next"])
        self.assertNotIn(other["recommended"], other["hidden_profiles"])
        # A choice made before is kept, and stays selectable: nothing is migrated or deleted.
        config.choose_profile(self.ctx, "rtx3060-next")
        kept = self.availability(RTX4070)
        self.assertEqual((kept["profile"], kept["hidden_profiles"]), ("rtx3060-next", []))
        config.choose_profile(self.ctx, "balanced")
        self.assertEqual(self.availability(RTX4070)["hidden_profiles"], ["rtx3060", "rtx3060-next"])
        self.assertIn("rtx3060-next", [p["id"] for p in config.schema(self.ctx)["profiles"]], "the profile itself stays")

    def test_rtx_4070_with_and_without_streamline(self):
        state = self.availability(RTX4070)
        self.assertEqual(state["recommended"], "performance")
        self.assertTrue(config.dlss_frame_generation_card(self.ctx))
        self.assertIn("Streamline", state["availability"]["dlss_fg"]["reason"])
        state = self.availability(RTX4070, streamline=True)
        self.assertTrue(state["availability"]["dlss_fg"]["available"])
        state = self.set("dlss_fg", True)
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-FrameGen") + 1], "2")
        self.assertNotIn("-NoFrameGen", argv)
        self.assertTrue(any("counted from the drawn ones" in w for w in state["describe"]["warnings"]))

    def test_rx_6800_has_no_dlss_and_starts_with_the_stretch(self):
        state = self.availability(RX6800)
        reason = state["availability"]["upscaler"]["values"][0]
        self.assertIn("NVIDIA RTX", reason)
        self.assertEqual(state["describe"]["upscaler"], "stretch")
        self.assertTrue(any('DLSS not available' in w for w in state["describe"]["warnings"]))
        language = common.language()
        common.set_language("ru")
        try:
            told = next(str(w) for w in config.describe(self.ctx)["warnings"] if "DLSS" in str(w))
        finally:
            common.set_language(language)
        self.assertIn("растян", told)
        self.assertNotIn("anti-aliasing", told, "no half of a warning stays in English")
        argv = config.play_command(self.ctx)
        self.assertIn("-NoDlss", argv)
        self.assertNotIn("-Dlss", argv)
        self.set("upscaler", "stretch")
        with self.assertRaises(ApiError):
            self.set("upscaler", "dlss")

    def test_no_dlss_files(self):
        state = self.availability(RTX3060, dlss=False)
        self.assertIn("Get-NVIDIA-DLSS.cmd", state["availability"]["upscaler"]["values"][0])
        self.assertEqual(state["describe"]["upscaler"], "stretch")
        self.assertIn("-NoDlss", config.play_command(self.ctx))
        state = self.availability(RTX3060, built="diagnostics,mimalloc")
        self.assertIn('without DLSS', state["availability"]["upscaler"]["values"][0])

    def test_series_x_on_32_and_on_64_gb(self):
        self.set("console", "series-x")
        state = self.availability(RTX3060, RAM32)
        self.assertTrue(any("about 34 GB" in w for w in state["describe"]["warnings"]))
        self.assertIsNotNone(state["availability"]["console"]["note"])
        self.assertEqual(state["describe"]["commit_cushion_mb"], 38912)
        state = self.availability(RTX3060, RAM64)
        self.assertFalse(any("34 ГБ" in w for w in state["describe"]["warnings"]))
        self.assertEqual(state["describe"]["commit_cushion_mb"], 0)

    def test_the_play_build_only_when_it_is_there(self):
        with self.assertRaises(ApiError):
            self.set("build_play", True)
        self.availability(RTX3060, play=True)
        self.set("build_play", True)
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-Build") + 1], "play")

    def test_experimental_switches_show_once_the_runtime_lists_them(self):
        state = self.availability(RTX3060)
        self.assertTrue(state["availability"]["exp_send_thread"]["hidden"])
        with self.assertRaises(ApiError):
            self.set("exp_send_thread", True)
        state = self.availability(RTX3060, switches=("LEONIDA_SEND_THREAD",))
        self.assertFalse(state["availability"]["exp_send_thread"]["hidden"])
        self.assertTrue(state["availability"]["exp_bar_pool"]["hidden"])
        self.set("exp_send_thread", True)
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-MoreText") + 1], "LEONIDA_SEND_THREAD=1")

    def test_unknown_card_does_not_block_dlss(self):
        state = self.availability(None)
        self.assertEqual(state["describe"]["upscaler"], "dlss-quality")
        self.assertIn("not detected yet", state["availability"]["dlss_fg"]["reason"])


# ---------------------------------------------------------------- measured runs

class MeasuredTests(Base):
    STATUS = {"version": 1, "updated_unix_ms": 0, "scene": {"fps_average": 21.4, "fps_median": 23.2,
                                                            "fps_1_percent_low": 7.5, "frames": 3000,
                                                            "seconds": 140.0, "frame_ms_median": 43.0}}

    def test_a_run_that_reached_the_scene_is_kept_for_its_profile(self):
        started = {"at": 1.0, "profile_id": "performance", "profile_name": 'Performance',
                   "options": config.profile_options("performance")}
        self.assertTrue(config._record_run(self.ctx, started, self.STATUS))
        short = json.loads(json.dumps(self.STATUS))
        short["scene"]["seconds"] = 5
        self.assertFalse(config._record_run(self.ctx, dict(started, profile_id="lite"), short))
        got = config.full_state(self.ctx)["measured"]
        self.assertEqual(set(got), {"performance"})
        self.assertEqual(got["performance"]["scene"]["fps_average"], 21.4)
        self.assertEqual(got["performance"]["title_graphics"], "performance")

    def test_the_runners_history_when_it_names_the_profile(self):
        class Runner:
            @staticmethod
            def is_running():
                return False

            @staticmethod
            def history(_ctx):
                return [{"ended": 2_000_000_000, "describe": {"profile_id": "lite", "fps_cap": 30},
                         "status": {"scene": {"fps_average": 22.5, "seconds": 300}}},
                        {"ended": 2_000_000_100, "status": {"scene": {"fps_average": 9.0}}}]   # no profile: left out

        self.ctx.modules["runner"] = Runner()
        got = config.measured(self.ctx)
        self.assertEqual(set(got), {"lite"})
        self.assertEqual((got["lite"]["scene"]["fps_average"], got["lite"]["source"]), (22.5, "runner"))

    def test_play_command_notes_the_profile_for_the_run_it_starts(self):
        config.choose_profile(self.ctx, "lite")
        config.play_command(self.ctx)
        self.assertEqual(config._built[id(self.ctx)]["profile_id"], "lite")


# ---------------------------------------------------------------- the real start script, dry

def clean_env() -> dict:
    return {k: v for k, v in os.environ.items() if not k.upper().startswith("LEONIDA_")}


STAND_IN_SCRIPT = """param(
    [ValidateSet('', 'rtx3060', 'rtx3060-next')][string]$Preset = ''
)
if ($Preset -eq 'rtx3060') {
    $Stable = $true
} elseif ($Preset -eq 'rtx3060-next') {
    $next = [ordered]@{
        LEONIDA_TEST_ONE = 'a'; LEONIDA_TEST_TWO = '2'
    }
    $nextTitle = 'manualMipBias=-0.5'
}
"""


class PresetProfileTests(Base):
    """The RTX-optimized profile: a start through the script's -Preset, as the owner's Play-VIctory.cmd makes it."""

    repo_options = {"play": True}

    def setUp(self):
        super().setUp()
        (self.repo / "scripts" / "play-d3d12.ps1").write_text(STAND_IN_SCRIPT, encoding="utf-8", newline="\n")

    def owner_command(self) -> list[str]:
        return self.head() + ["-Preset", "rtx3060-next", "-FpsCap", "40", "-MoreText", "LEONIDA_FPS_CAP_CUTSCENE=25",
                              "-Fullscreen", "-PresentScale", "fit", "-Build", "play"]

    def test_the_command_is_play_victory_cmds_own(self):
        state = config.choose_profile(self.ctx, "rtx3060-next")
        self.assertEqual(state["profile"], "rtx3060-next")
        self.assertEqual(config.play_command(self.ctx), self.owner_command())
        self.assertEqual(config.play_command(self.ctx, prepare_only=True), self.owner_command() + ["-PrepareOnly"])
        d = config.describe(self.ctx)
        self.assertEqual((d["preset"], d["build"], d["fps_cap"], d["cutscene_cap"]), ("rtx3060-next", "play", 40, 25))
        self.assertEqual(d["preset_more"], {"LEONIDA_TEST_ONE": "a", "LEONIDA_TEST_TWO": "2"})
        self.assertEqual(d["preset_title"], "manualMipBias=-0.5")
        self.assertIsNone(d["preset_problem"])
        self.assertTrue(state["options"]["build_play"])

    def test_the_variants_keep_the_profile_and_other_changes_make_it_custom(self):
        config.choose_profile(self.ctx, "rtx3060-next")
        self.assertEqual(self.set("fps_cap", 30)["profile"], "rtx3060-next")
        self.assertEqual(self.set("cutscene_cap", 0)["profile"], "rtx3060-next")
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-FpsCap"):argv.index("-FpsCap") + 2], ["-FpsCap", "30"])
        self.assertNotIn("-MoreText", argv)
        self.set("cutscene_cap", 25)
        state = self.set("sharpen", 0.5)          # not one of the profile's variants: the explicit switches now
        self.assertEqual(state["profile"], "custom")
        argv = config.play_command(self.ctx)
        self.assertNotIn("-Preset", argv)
        self.assertEqual(argv[argv.index("-TitleSet") + 1],
                         "manualMipBias=-0.5;waterReflectionResX=1024;waterReflectionResY=512")
        more = dict(pair.split("=", 1) for pair in argv[argv.index("-MoreText") + 1].split(";"))
        self.assertEqual({k: more.get(k) for k in ("LEONIDA_AMBIENT_FLOOR", "LEONIDA_SAMPLER_MIN_ANISO",
                                                   "LEONIDA_SHADOW_BILINEAR", "LEONIDA_FPS_CAP_CUTSCENE")},
                         {"LEONIDA_AMBIENT_FLOOR": "0.3", "LEONIDA_SAMPLER_MIN_ANISO": "16",
                          "LEONIDA_SHADOW_BILINEAR": "1", "LEONIDA_FPS_CAP_CUTSCENE": "25"})

    def test_other_modules_values_follow_the_cutscene_cap(self):
        class Controls:
            @staticmethod
            def more_text(_ctx):
                return ["LEONIDA_MOUSE_SENSITIVITY=1.5"]

        self.ctx.modules["controls"] = Controls
        config.choose_profile(self.ctx, "rtx3060-next")
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-MoreText") + 1],
                         "LEONIDA_FPS_CAP_CUTSCENE=25;LEONIDA_MOUSE_SENSITIVITY=1.5")

    def test_no_play_build_refuses_with_the_reason(self):
        (self.repo / "d3d12" / "target" / "play" / "leonida.exe").unlink()
        config.choose_profile(self.ctx, "rtx3060-next")
        with self.assertRaises(ApiError) as caught:
            config.play_command(self.ctx)
        self.assertEqual(caught.exception.status, 409)
        self.assertIn("no play build", caught.exception.message)
        self.assertTrue(any("play build" in w for w in config.describe(self.ctx)["warnings"]))

    def test_a_script_without_the_preset_refuses(self):
        (self.repo / "scripts" / "play-d3d12.ps1").write_text(
            "param([ValidateSet('', 'rtx3060')][string]$Preset = '')\n", encoding="utf-8", newline="\n")
        config.choose_profile(self.ctx, "rtx3060-next")
        with self.assertRaises(ApiError) as caught:
            config.play_command(self.ctx)
        self.assertIn("does not know the preset rtx3060-next", caught.exception.message)

    def test_the_recommendation_on_an_rtx_3060_is_the_reference_with_the_play_build(self):
        env = config.environment(self.ctx, facts=RTX3060, ram_gb=31.9)
        self.assertEqual(config.recommended_profile(env), "rtx3060-next")
        (self.repo / "d3d12" / "target" / "play" / "leonida.exe").unlink()
        env = config.environment(self.ctx, facts=RTX3060, ram_gb=31.9)
        self.assertEqual(config.recommended_profile(env), "rtx3060")

    def test_a_version_1_file_reads_as_it_was(self):
        self.ctx.write_json("config", {"version": 1, "profile": "rtx3060", "options": {"fps_cap": 20},
                                       "per_profile_overrides": {"rtx3060": {"fps_cap": 20}}})
        state = config.full_state(self.ctx)
        self.assertEqual((state["profile"], state["options"]["fps_cap"], state["options"]["cutscene_cap"]),
                         ("rtx3060", 20, 0))


@unittest.skipUnless(POWERSHELL and os.name == "nt", "requires Windows PowerShell")
@unittest.skipIf(not (ROOT / "scripts" / "play-d3d12.ps1").is_file(), "needs scripts\\play-d3d12.ps1 of a full Leonida Continued checkout")
@unittest.skipIf((ROOT / "d3d12" / "leonida-settings.txt").exists(),
                 "the F1 menu's saved settings go over the launcher's switches here")
class DryRunTests(unittest.TestCase):
    """scripts/play-d3d12.ps1 -DryRun with each profile's own command, against an empty game_scarlett_master.exe:
    exit 0, and the words of its "@leonida picture" line are what describe() says."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = Path(tempfile.mkdtemp(prefix="cognac-dry-"))
        (cls.tmp / "game").mkdir()
        (cls.tmp / "game" / "game_scarlett_master.exe").touch()
        cls.ctx = common.Context(repo=str(ROOT), settings_dir=str(cls.tmp / "settings"), can_run=False)
        cls.ctx.modules["config"] = config
        cls.ctx.update_settings(game_dir=str(cls.tmp / "game"))
        config.remember_facts(cls.ctx, None)   # what the script does not know either: the card

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def dry(self):
        argv = config.play_command(self.ctx) + ["-DryRun"]
        if "-SkipMemoryCheck" not in argv:
            argv.append("-SkipMemoryCheck")
        argv[0] = POWERSHELL
        done = subprocess.run(argv[:1] + ["-NonInteractive"] + argv[1:], env=clean_env(), capture_output=True,
                              encoding="utf-8", errors="replace", timeout=180)
        picture = None
        for line in done.stdout.splitlines():
            if line.startswith("@leonida picture "):
                picture = dict(word.split("=", 1) for word in line.split()[2:] if "=" in word)
        settings = dict(line.split("=", 1) for line in done.stdout.splitlines()
                        if line.startswith("LEONIDA_") and "=" in line)
        return done, picture, settings

    def check(self, label: str):
        done, picture, settings = self.dry()
        self.assertEqual(done.returncode, 0, f"{label}: {done.stdout}{done.stderr}")
        self.assertIsNotNone(picture, f"{label}: {done.stdout}")
        d = config.describe(self.ctx)
        expected = {
            "console": d["console"], "output": f"{d['output'][0]}x{d['output'][1]}",
            "render": f"{d['render'][0]}x{d['render'][1]}", "upscaler": d["upscaler"],
            "dynamic": "off" if not d["dynamic_resolution"] else picture.get("dynamic"),
            "cap": str(d["fps_cap"]) if d["fps_cap"] else "none", "sharpen": config._num_text(d["sharpen"]),
            "title": d["title_graphics"], "anisotropy": d["anisotropy_arg"] or "title",
            "raytracing": "on" if d["ray_tracing"] else "off",
        }
        self.assertEqual({key: picture.get(key) for key in expected}, expected, label)
        self.assertAlmostEqual(float(picture["scale"]), d["render_scale"], places=3, msg=label)
        if d["dynamic_resolution"]:
            self.assertTrue(picture["dynamic"].startswith("from-"), label)
        return settings

    def test_every_profile(self):
        for pid in ("performance", "lite", "balanced", "quality", "rtx3060"):
            config.choose_profile(self.ctx, pid)
            settings = self.check(pid)
            self.assertEqual(settings.get("LEONIDA_TITLE_GRAPHICS"), config.profile_options(pid)["title_graphics"])
            self.assertEqual(settings.get("LEONIDA_FULLSCREEN"), "1")
            self.assertNotIn("LEONIDA_FRAME_GEN", settings)

    def test_the_rtx_optimized_profile_is_play_victory_cmds_start(self):
        # Play-VIctory.cmd: -Preset rtx3060-next -FpsCap 40 -MoreText "LEONIDA_FPS_CAP_CUTSCENE=25" -Fullscreen
        # -PresentScale fit -Build play; the real script accepts it and its preset gives the candidates.
        if not (ROOT / "d3d12" / "target" / "play" / "leonida.exe").is_file():
            self.skipTest("no play build in this checkout")
        config.choose_profile(self.ctx, "rtx3060-next")
        argv = config.play_command(self.ctx)
        self.assertEqual(argv[argv.index("-Preset"):],
                         ["-Preset", "rtx3060-next", "-FpsCap", "40", "-MoreText", "LEONIDA_FPS_CAP_CUTSCENE=25",
                          "-Fullscreen", "-PresentScale", "fit", "-Build", "play"])
        done, picture, settings = self.dry()
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertEqual((picture.get("console"), picture.get("upscaler"), picture.get("cap"), picture.get("title")),
                         ("series-s", "dlss-quality", "40", "balanced"), done.stdout)
        self.assertEqual(settings.get("LEONIDA_FPS_CAP_CUTSCENE"), "25")
        presets = config.script_presets(str(ROOT))
        for name, value in presets["rtx3060-next"]["more"].items():   # the preset's own candidates, as it has them now
            self.assertEqual(settings.get(name), value, name)

    def test_custom_title_keys_lighting_and_series_x(self):
        config.choose_profile(self.ctx, "performance")
        config.set_option(self.ctx, "lod_scale", 0.5)
        config.set_option(self.ctx, "mip_bias", -0.5)
        config.set_option(self.ctx, "particle_shadows", True)
        config.set_option(self.ctx, "ambient", 0.95)
        config.set_option(self.ctx, "tearing", True)
        config.set_option(self.ctx, "fps_cap", 0)
        config.set_option(self.ctx, "anisotropy", 8)
        settings = self.check("custom")
        self.assertEqual((settings.get("LEONIDA_AMBIENT"), settings.get("LEONIDA_TEARING")), ("0.95", "1"))
        config.set_option(self.ctx, "console", "series-x")
        self.check("series-x, the title's dynamic resolution")
        config.set_option(self.ctx, "dynamic_resolution", False)
        self.check("series-x, 1440 held")
        config.set_option(self.ctx, "console", "series-s")
        self.check("back to series-s")


if __name__ == "__main__":
    unittest.main()
