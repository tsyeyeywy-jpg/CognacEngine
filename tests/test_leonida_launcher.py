"""tools/leonida_launcher.py: settings, the command line and the mod list (no display, no game data).

    python -I tests/test_leonida_launcher.py -v
"""
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import unittest
import unittest.mock

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import leonida_launcher as launcher  # noqa: E402


def settings(**changes):
    value = dict(launcher.DEFAULTS, game_dir="D:/Games/GTA")
    value.update(changes)
    return value


class SettingsTests(unittest.TestCase):
    def test_round_trip_and_line_endings(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "sub", "launcher.json")
            launcher.save_settings(settings(dlss=False, resolution="1080", data_dir="E:/d"), path)
            with open(path, "rb") as f:
                raw = f.read()
            self.assertNotIn(b"\r", raw)
            self.assertTrue(raw.endswith(b"}\n"))
            loaded = launcher.load_settings(path)
            self.assertFalse(loaded["dlss"])
            self.assertEqual((loaded["resolution"], loaded["data_dir"]), ("1080", "E:/d"))

    def test_missing_or_broken_file_gives_defaults(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(launcher.load_settings(os.path.join(tmp, "none.json")), launcher.DEFAULTS)
            bad = os.path.join(tmp, "bad.json")
            Path(bad).write_text("{not json", encoding="utf-8")
            self.assertEqual(launcher.load_settings(bad), launcher.DEFAULTS)

    def test_a_file_saved_by_notepad_or_powershell_reads(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "launcher.json")
            Path(path).write_bytes(b"\xef\xbb\xbf" + json.dumps({"game_dir": "E:/game", "data_dir": "E:/d"}).encode())
            self.assertFalse(launcher.settings_unreadable(path))
            loaded = launcher.load_settings(path)
            self.assertEqual((loaded["game_dir"], loaded["data_dir"]), ("E:/game", "E:/d"))

    def test_the_file_is_written_whole_or_not_at_all(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "launcher.json")
            launcher.save_settings(settings(data_dir="E:/d"), path)
            before = Path(path).read_bytes()

            def cut(data, f, **kw):
                f.write('{"data_dir": "E:')
                raise OSError(28, "No space left on device")

            with unittest.mock.patch.object(launcher.json, "dump", cut), self.assertRaises(OSError):
                launcher.save_settings(settings(data_dir="F:/other"), path)
            self.assertEqual(Path(path).read_bytes(), before)
            self.assertEqual(os.listdir(tmp), ["launcher.json"])

    def test_a_file_that_does_not_read_is_kept_beside_the_new_one(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "launcher.json")
            self.assertFalse(launcher.settings_unreadable(path), "none at all is a first start")
            Path(path).write_bytes(b"\0" * 300)                    # what a power cut can leave
            self.assertTrue(launcher.settings_unreadable(path))
            launcher.save_settings(settings(data_dir="E:/d"), path)
            self.assertEqual(launcher.load_settings(path)["data_dir"], "E:/d")
            self.assertEqual(Path(path + ".corrupt").read_bytes(), b"\0" * 300)

    def test_wrong_types_and_unknown_keys_are_dropped(self):
        got = launcher.normalise({"dlss": "yes", "resolution": "999", "game_dir": 5, "extra": 1, "log": True})
        self.assertEqual(got["dlss"], True)
        self.assertEqual(got["resolution"], "")
        self.assertEqual(got["game_dir"], "")
        self.assertTrue(got["log"])
        self.assertNotIn("extra", got)
        self.assertEqual(launcher.normalise([1]), launcher.DEFAULTS)

    def test_game_folder_check(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertFalse(launcher.game_exe_present(tmp))
            Path(tmp, launcher.EXPECTED_EXE).write_bytes(b"")
            self.assertTrue(launcher.game_exe_present(tmp))
            self.assertFalse(launcher.game_exe_present(""))


class CommandTests(unittest.TestCase):
    def test_default_windows_command(self):
        command = launcher.play_command(settings(), repo="R", windows=True)
        self.assertEqual(command[:6], ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                                       os.path.join("R", "scripts", "play-d3d12.ps1")])
        # The console is always named: the script runs Series X when told neither, whatever the page showed.
        self.assertEqual(command[6:], ["-Game", "D:/Games/GTA", "-SeriesX"])

    def test_every_option_maps_to_its_switch(self):
        command = launcher.play_command(
            settings(data_dir="E:/d", dlss=False, ray_tracing=True, smooth_motion=True, precompile=False,
                     series_x=True, quality=True, resolution="1440", capture=True, log=True),
            repo="R", windows=True)
        self.assertEqual(command[6:], ["-Game", "D:/Games/GTA", "-Data", "E:/d", "-SeriesX", "-NoDlss",
                                       "-RayTracing", "-SmoothMotion", "-NoPrecompile", "-Quality",
                                       "-Resolution", "1440", "-Capture", "-Log"])

    def test_the_newer_switches(self):
        got = launcher.switch_args(settings(series_s=True, series_x=True, dlss_mode="balanced", frame_gen=3,
                                            resolution="1080", aspect="21:9", present_scale="stretch",
                                            adapter="5070"))
        # Series S wins over Series X, and -Resolution is left out with a DLSS mode, as the script asks
        self.assertEqual(got, ["-SeriesS", "-Dlss", "balanced", "-FrameGen", "3", "-Aspect", "21:9",
                               "-PresentScale", "stretch", "-Adapter", "5070"])
        self.assertEqual(launcher.switch_args(settings(dlss=False, dlss_mode="quality", resolution="1080")),
                         ["-SeriesX", "-NoDlss", "-Resolution", "1080"])
        self.assertEqual(launcher.switch_args(settings(present_scale="stretch")), ["-SeriesX"])   # only with -Aspect

    def test_the_newer_settings_are_checked(self):
        got = launcher.normalise({"frame_gen": False, "dlss_mode": "max", "aspect": "21:9; calc", "adapter": 'a"b',
                                  "present_scale": "fill", "series_s": True, "series_x": True})
        self.assertEqual((got["frame_gen"], got["dlss_mode"], got["aspect"], got["adapter"], got["present_scale"]),
                         (0, "", "", "", ""))
        self.assertEqual((got["series_s"], got["series_x"]), (True, False))
        kept = launcher.normalise({"frame_gen": 4, "dlss_mode": "ultra", "aspect": " auto ", "adapter": "#1"})
        self.assertEqual((kept["frame_gen"], kept["dlss_mode"], kept["aspect"], kept["adapter"]),
                         (4, "ultra", "auto", "#1"))

    @unittest.skipIf(not (ROOT / "scripts" / "play-d3d12.ps1").is_file(), "needs scripts\\play-d3d12.ps1 of a full Leonida Continued checkout")
    def test_switches_exist_in_the_script(self):
        text = (ROOT / "scripts" / "play-d3d12.ps1").read_text(encoding="utf-8")
        every = settings(dlss=False, ray_tracing=True, smooth_motion=True, precompile=False, series_x=True,
                         quality=True, resolution="720", capture=True, log=True, aspect="32:9",
                         present_scale="fit", adapter="#1", frame_gen=2)
        newer = settings(series_s=True, dlss_mode="quality")
        preset = settings(preset="rtx3060", dlss_mode="performance")
        for arg in launcher.switch_args(every) + launcher.switch_args(newer) + launcher.switch_args(preset):
            if arg.startswith("-") and arg[1:].isalpha():
                self.assertIn("$" + arg[1:], text, arg)
        self.assertIn("$Game", text)
        self.assertIn("$Data", text)

    def test_the_console_is_always_one_and_named(self):
        # This PC's launcher.json of 2026-12-01: the page's "Series X profile" box left unticked, and the script ran
        # Series X all the same (no switch). It reads as the page showed it: Series S.
        mine = launcher.normalise({"game_dir": "D:/g", "data_dir": "D:/LeonidaData", "series_x": False,
                                   "series_s": False, "log": True})
        self.assertEqual((mine["series_s"], mine["series_x"]), (True, False))
        self.assertIn("-SeriesS", launcher.switch_args(mine))
        self.assertNotIn("-SeriesX", launcher.switch_args(mine))
        # A new install: the script's own default, now named on the command line.
        fresh = launcher.normalise({})
        self.assertEqual((fresh["series_s"], fresh["series_x"]), (False, True))
        for data in ({}, {"series_x": True}, {"series_s": True}, {"series_s": True, "series_x": True},
                     {"series_s": False, "series_x": False}, {"series_s": "yes", "series_x": 1}):
            args = launcher.switch_args(launcher.normalise(data))
            self.assertEqual(sum(a in ("-SeriesS", "-SeriesX") for a in args), 1, data)
            got = launcher.normalise(data)
            self.assertNotEqual(got["series_s"], got["series_x"], data)

    @unittest.skipIf(not (ROOT / "scripts" / "play-d3d12.ps1").is_file(), "needs scripts\\play-d3d12.ps1 of a full Leonida Continued checkout")
    def test_a_preset_names_itself_and_leaves_its_set_to_the_script(self):
        everything = launcher.normalise({"preset": "rtx3060", "series_x": True, "ray_tracing": True,
                                         "smooth_motion": True, "frame_gen": 2, "quality": True, "resolution": "1440",
                                         "dlss": False, "log": True, "precompile": False, "adapter": "3060"})
        # The script refuses -SeriesX, -RayTracing, -SmoothMotion, -FrameGen, -NoDlss, -Quality and -Resolution
        # beside -Preset rtx3060: none of them goes with it.
        self.assertEqual(launcher.switch_args(everything), ["-Preset", "rtx3060", "-NoPrecompile", "-Adapter", "3060",
                                                            "-Log"])
        self.assertEqual(launcher.switch_args(launcher.normalise({"preset": "rtx3060", "dlss_mode": "performance"})),
                         ["-Preset", "rtx3060", "-Dlss", "performance"])
        self.assertEqual(launcher.normalise({"preset": "rtx2060"})["preset"], "")
        self.assertEqual(set(launcher.PRESET_LABELS), set(launcher.CHOICES["preset"]))
        # Every preset the Settings page offers is one the script takes. The script may know more: rtx3060-next is
        # the COGNAC launcher's (launcher/cognac/backend/config.py), not this page's.
        text = (ROOT / "scripts" / "play-d3d12.ps1").read_text(encoding="utf-8")
        accepted = re.search(r"\[ValidateSet\(([^)]*)\)\]\[string\]\$Preset", text)
        self.assertIsNotNone(accepted, "play-d3d12.ps1 lists its presets")
        accepted = set(re.findall(r"'([^']*)'", accepted.group(1)))
        self.assertLessEqual(set(launcher.CHOICES["preset"]), accepted)
        self.assertIn("rtx3060-next", accepted)

    @unittest.skipIf(not (ROOT / "scripts" / "play-d3d12.ps1").is_file(), "needs scripts\\play-d3d12.ps1 of a full Leonida Continued checkout")
    def test_the_stable_profile_is_one_preset_and_never_captures(self):
        # The button's options: the preset alone, whatever else the Settings page has (the script refuses -Capture
        # beside it; a DLSS mode turns DLSS on in that mode).
        stable = launcher.normalise({"preset": launcher.STABLE_PRESET, "capture": True, "series_x": True,
                                     "ray_tracing": True, "frame_gen": 2, "measure": True})
        self.assertEqual(launcher.switch_args(stable), ["-Preset", "rtx3060-12gb", "-Measure"])
        with_dlss = launcher.normalise({"preset": launcher.STABLE_PRESET, "dlss_mode": "performance", "log": True})
        self.assertEqual(launcher.switch_args(with_dlss), ["-Preset", "rtx3060-12gb", "-Dlss", "performance", "-Log"])
        # The stretch of before is still a preset of the Settings page.
        self.assertIn("rtx3060-stable", launcher.CHOICES["preset"])
        self.assertIn(launcher.STABLE_PRESET, launcher.CHOICES["preset"])
        self.assertEqual(launcher.STABLE_BUTTON, 'RTX 3060 — sharp, stable 20 FPS')
        text = (ROOT / "scripts" / "play-d3d12.ps1").read_text(encoding="utf-8")
        self.assertIn("$Measure", text)

    def test_how_a_start_ended_is_never_a_bare_code_0(self):
        self.assertEqual(launcher.describe_exit(0), "Exited normally (code 0)")
        # leonida.exe ended by abort() after "LLVM ERROR: out of memory": a fast fail, as Windows reports it and as
        # a script hands it on.
        for code in (0xC0000409, -1073740791):
            self.assertEqual(launcher.describe_exit(code), "Crashed: fast fail: abort() or a fatal error (0xC0000409)")
        self.assertEqual(launcher.describe_exit(75), "Not started: not enough memory (code 75)")
        self.assertEqual(launcher.describe_exit(70), "Ended with a fatal error in its log (code 70)")
        self.assertEqual(launcher.describe_exit(2), "Not started (code 2): see the output")
        self.assertEqual(launcher.describe_exit(3), "Crashed: abort() (0x00000003)")
        self.assertEqual(launcher.describe_exit(0xC0000005), "Crashed: access violation (0xC0000005)")
        self.assertEqual(launcher.describe_exit(0xC1234567), "Crashed (0xC1234567)")
        self.assertEqual(launcher.describe_exit(1), "Failed with code 1")
        self.assertEqual(launcher.describe_exit(1, stopped=True), "Stopped")
        for code in (70, 75, 3, 0xC0000409, 1, 2):
            self.assertNotIn("code 0)", launcher.describe_exit(code))

    def test_the_memory_dialog_is_the_last_check(self):
        nl = "\n"
        lines = [line + nl for line in (
            "Series S, output 1920x1080. F1 in the game: settings.",
            "Memory check: Series S takes about 20 GB", "  commit     1.2 GB free  NOT ENOUGH",
            "Memory check: Series S takes about 20 GB", "  commit     15.9 GB free  NOT ENOUGH: 4.1 GB short",
            "", "  - Close programs that hold memory",
            "Not started: not enough memory (above: what to do).")]
        self.assertEqual(launcher.memory_report(lines).splitlines(),
                         ["Memory check: Series S takes about 20 GB", "  commit     15.9 GB free  NOT ENOUGH: 4.1 GB short",
                          "  - Close programs that hold memory", "Not started: not enough memory (above: what to do)."])
        self.assertIn("see the output", launcher.memory_report(["nothing here" + nl]))

    @unittest.skipIf(not (ROOT / "scripts" / "play-d3d12.ps1").is_file(), "needs scripts\\play-d3d12.ps1 of a full Leonida Continued checkout")
    def test_preparing_ahead_starts_no_game_and_takes_nothing_of_a_run(self):
        command = launcher.prepare_command(settings(preset=launcher.STABLE_PRESET, precompile=False, capture=True,
                                                    measure=True, log=True), repo="R", windows=True)
        self.assertEqual(command[6:], ["-Game", "D:/Games/GTA", "-Preset", "rtx3060-12gb", "-Log", "-PrepareOnly"])
        with self.assertRaises(ValueError):
            launcher.prepare_command(settings(), windows=False)
        for script in ("scripts/play-d3d12.ps1", "d3d12/scripts/play-nvidia.ps1"):
            self.assertIn("$PrepareOnly", (ROOT / script).read_text(encoding="utf-8"), script)
        self.assertTrue(launcher.verdict_text("prepared", 0, None).startswith("Cache prepared"))
        self.assertFalse(launcher.got_going("prepared", None))   # no run: nothing to remember as one that worked

    def test_linux_command(self):
        command = launcher.play_command(settings(game_dir="/g", series_x=True, dlss=False), repo="/r",
                                        windows=False)
        self.assertEqual(command, ["sh", os.path.join("/r", "scripts", "play-linux.sh"),
                                   os.path.join("/g", launcher.EXPECTED_EXE), "--series-x"])

    def test_no_game_folder_is_refused(self):
        with self.assertRaises(ValueError):
            launcher.play_command(settings(game_dir="  "), windows=True)

    def test_tools(self):
        self.assertEqual(launcher.tool_command("get_dlss", repo="R", windows=True)[:2], ["cmd", "/c"])
        self.assertTrue(launcher.tool_command("build", repo="R", windows=True)[-1].endswith("build-nvidia.ps1"))
        with self.assertRaises(ValueError):
            launcher.tool_command("build", windows=False)
        with self.assertRaises(ValueError):
            launcher.tool_command("nope", windows=True)

    def test_state_follows_the_scripts_messages(self):
        state = "Starting"
        for line, want in (("Series S, 720p. F1 in the game: settings.\n", "Starting"),
                           ("Precompiling shaders (minutes) ...\n", "Preparing shaders"),
                           ("  1000 shaders\n", "Preparing shaders"),
                           ("log: x.log\n", "Running")):
            state = launcher.state_for_line(state, line)
            self.assertEqual(state, want, line)
        self.assertEqual(launcher.state_for_line("Starting", "Building the layer (a few minutes) ...\n"),
                         "Building the runtime")


def run_status(**changes):
    """A status file as leonida.exe writes it (LEONIDA_STATUS_FILE): the scene reached and drawn."""
    times = {"frames": 5000, "seconds": 330.0, "fps_average": 15.2, "fps_median": 15.6, "fps_1_percent_low": 9.1,
             "fps_least": 2.5, "frame_ms_longest": 400.0, "frames_of_250_ms_or_more": 3}
    value = {"pid": 4242, "uptime_ms": 400000, "phase": "scene", "ended": None, "last_frame_age_ms": 40,
             "phases": {"start": 0, "title_started": 500, "first_frame": 5000, "scene": 48000},
             "now": {"fps": 15.1, "frame_ms": 66.2, "draws": 2100, "scene": True},
             "all": dict(times, frames=8000), "scene": times,
             "pipelines": {"queued": 0, "made": 120, "loaded": 2300},
             "memory": {"commit_left_mb": 5300, "card_used_mb": 8500, "card_budget_mb": 11345}}
    value.update(changes)
    return value


class StagesTests(unittest.TestCase):
    def test_the_scripts_marks_are_read_and_other_lines_are_not(self):
        self.assertEqual(launcher.parse_mark("@leonida stage=check\n"), {"stage": "check"})
        self.assertEqual(launcher.parse_mark("  @leonida stage=run pid=1234\r\n"), {"stage": "run", "pid": "1234"})
        self.assertEqual(launcher.parse_mark("@leonida progress stage=pipelines done=120 total=721 left=45"),
                         {"stage": "pipelines", "done": "120", "total": "721", "left": "45"})
        # A path takes the rest of its line: a user name may hold a space.
        self.assertEqual(launcher.parse_mark("@leonida status=C:\\Users\\A B\\AppData\\Local\\Leonida\\run-status.json"),
                         {"status": "C:\\Users\\A B\\AppData\\Local\\Leonida\\run-status.json"})
        self.assertEqual(launcher.parse_mark("@leonida log="), {"log": ""})
        self.assertEqual(launcher.parse_mark("@leonida stage=end verdict=early code=76"),
                         {"stage": "end", "verdict": "early", "code": "76"})
        for line in ("Precompiling shaders ...", "  120 of 721, 20 s", "", "leonida: @leonida stage=run"):
            self.assertIsNone(launcher.parse_mark(line), line)

    def test_progress_is_done_of_total_and_about_how_long(self):
        mark = launcher.parse_mark("@leonida progress stage=pipelines done=120 total=721 left=95")
        self.assertEqual(launcher.progress_of(mark), (120, 721, 95))
        self.assertEqual(launcher.progress_text("pipelines", 120, 721, 95),
                         "120 of 721 pipelines (PSO) (16%), about 1 min 35 s left")
        # The first line of a stage has no time yet, and the last one none left.
        self.assertEqual(launcher.progress_of(launcher.parse_mark("@leonida progress stage=pipelines done=0 total=721")),
                         (0, 721, None))
        self.assertEqual(launcher.progress_of(launcher.parse_mark("@leonida progress stage=pipelines done=5 total=9 left=")),
                         (5, 9, None))
        self.assertEqual(launcher.progress_text("pipelines", 721, 721, 0), "721 of 721 pipelines (PSO) (100%)")
        self.assertEqual(launcher.progress_text("shaders", 25000, None, None), "25000 shaders in cache")
        self.assertIsNone(launcher.progress_of({"stage": "run", "pid": "7"}))
        self.assertEqual([launcher.duration_text(s) for s in (0, 59.4, 60, 185, 3725)],
                         ["0 s", "59 s", "1 min 00 s", "3 min 05 s", "1 h 02 min"])

    @unittest.skipIf(not (ROOT / "scripts" / "play-d3d12.ps1").is_file(), "needs scripts\\play-d3d12.ps1 of a full Leonida Continued checkout")
    def test_the_stages_are_the_six_of_a_start_in_order(self):
        self.assertEqual([name for name, _ in launcher.STAGES],
                         ["check", "build", "shaders", "pipelines", "start", "run"])
        self.assertEqual(launcher.STAGE_NAMES["pipelines"], 'Shader compilation')
        # Every stage the scripts name is one the page has.
        for script in ("scripts/play-d3d12.ps1", "d3d12/scripts/play-nvidia.ps1"):
            text = (ROOT / script).read_text(encoding="utf-8")
            for name in launcher.re.findall(r"stage=([a-z]+)", text):
                self.assertIn(name, list(launcher.STAGE_NAMES) + ["end"], script)

    def test_the_status_file_is_read_or_left(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "run-status.json")
            self.assertIsNone(launcher.read_status(path))
            self.assertIsNone(launcher.read_status(""))
            Path(path).write_text('{"pid": 1, "phases": {"start": 0', encoding="utf-8")   # being written
            self.assertIsNone(launcher.read_status(path))
            Path(path).write_text(json.dumps(run_status()), encoding="utf-8")
            self.assertEqual(launcher.read_status(path)["pid"], 4242)
            Path(path).write_text("[1, 2]", encoding="utf-8")
            self.assertIsNone(launcher.read_status(path))

    def test_what_the_game_says_of_itself_while_it_runs(self):
        text = launcher.live_text(run_status())
        self.assertIn("15.1 FPS, frame 66 ms — game scene", text)
        self.assertIn("free commit 5.2 GB", text)
        self.assertIn("VRAM 8.3 of 11.1 GB", text)
        self.assertNotIn("in queue", text)
        # The title's logos draw 60 frames a second: that is said not to be the game's frame rate.
        logos = launcher.live_text(run_status(now={"fps": 60.0, "frame_ms": 16.7, "draws": 4, "scene": False}))
        self.assertIn("60.0 FPS, frame 17 ms — cutscenes and menus (this is not game FPS)", logos)
        waiting = launcher.live_text(run_status(pipelines={"queued": 460},
                                                memory={"commit_left_mb": 800, "card_used_mb": 0, "card_budget_mb": 0}))
        self.assertIn("shaders (PSO) in queue: 460", waiting)
        self.assertIn("free commit 0.8 GB (low!)", waiting)
        self.assertIn("no new frame for 10 s", launcher.live_text(run_status(last_frame_age_ms=10200)))
        before = launcher.live_text({"phases": {"start": 0, "device": 900}, "phase": "device", "uptime_ms": 3000})
        self.assertEqual(before, 'The game is starting: stage "device", 3 s')

    def test_how_a_start_ended_is_the_verdict_and_what_the_run_reached(self):
        ok = launcher.verdict_text("ok", 0, run_status())
        self.assertTrue(ok.startswith('Successful launch. Reached stage "scene" in 6 min 40 s; scene: average 15.2 FPS, '
                                      "median 15.6, 1% low 9.1, minimum 2.50; longest frame 400 ms"), ok)
        # A window that closed by itself with code 0 is not a start: the code alone said "exited normally".
        early = launcher.verdict_text("early", 76, run_status(uptime_ms=29000, ended="the title called exit",
                                                              scene={"frames": 0}))
        self.assertTrue(early.startswith("The game closed early: the launch did not happen (code 76). Reached stage"), early)
        self.assertIn("cutscenes and menus: average", early)
        self.assertIn("reason according to the game: the title called exit", early)
        self.assertEqual(launcher.verdict_text("no-frame", 76, None), "The game closed before the first frame (code 76)")
        self.assertEqual(launcher.verdict_text("crashed", -2147483645, None),
                         "Crash: breakpoint (0x80000003)")
        self.assertEqual(launcher.verdict_text("crashed", 70, None), "Crash (code 70)")
        self.assertEqual(launcher.verdict_text("closed", 0, None), 'Game closed (the player closed the window)')
        self.assertEqual(launcher.verdict_text("ok", 0, None, stopped=True), 'Stopped')
        # No verdict (the memory check stopped the start, an older script): the exit code's own words.
        self.assertEqual(launcher.verdict_text("", 75, None), "Not started: not enough memory (code 75)")
        self.assertEqual(launcher.verdict_text("unknown", 0, None), "Exited normally (code 0)")
        self.assertEqual(launcher.describe_exit(76), "Ended before it had got going (code 76)")
        for verdict in ("early", "no-frame", "not-started", "fatal-log"):
            self.assertNotIn("code 0)", launcher.verdict_text(verdict, 76, None))

    def test_a_start_that_got_going_is_remembered_and_only_such_a_one(self):
        self.assertTrue(launcher.got_going("ok", None))
        self.assertTrue(launcher.got_going("closed", run_status()))            # 330 s of the scene
        self.assertFalse(launcher.got_going("closed", run_status(scene={"frames": 300, "seconds": 20.0})))
        self.assertFalse(launcher.got_going("closed", None))
        for verdict in ("early", "no-frame", "not-started", "crashed", "fatal-log", "unknown", ""):
            self.assertFalse(launcher.got_going(verdict, run_status()), verdict)
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "launcher.json")
            ran = settings(preset=launcher.STABLE_PRESET, series_s=True, series_x=False, data_dir="D:/d")
            kept = launcher.remember_good(ran, "сцена: средний 15.2 FPS", when="2026-12-01 18:00")
            launcher.save_settings(kept, path)
            loaded = launcher.load_settings(path)
            self.assertEqual(loaded["last_good"]["options"]["preset"], launcher.STABLE_PRESET)
            self.assertEqual((loaded["last_good"]["when"], loaded["last_good"]["note"]),
                             ("2026-12-01 18:00", "сцена: средний 15.2 FPS"))
            self.assertNotIn("game_dir", loaded["last_good"]["options"])     # the options, not the folders
            # Laid over other settings it starts as it did then, in the folders of now.
            now = launcher.normalise(dict(loaded, preset="", series_x=True, series_s=False, game_dir="E:/g"))
            again = launcher.with_last_good(now)
            self.assertEqual((again["preset"], again["game_dir"]), (launcher.STABLE_PRESET, "E:/g"))
            self.assertEqual(launcher.switch_args(launcher.normalise(again)), ["-Preset", "rtx3060-12gb"])
        self.assertIsNone(launcher.with_last_good(launcher.normalise({})))
        self.assertNotIn("last_good", launcher.normalise({"last_good": "yes"}))
        self.assertNotIn("last_good", launcher.normalise({"last_good": {"options": 5}}))

    def test_the_last_error_is_the_scripts_line_of_it(self):
        lines = ["leonida.exe ended with code 0x80000003 (-2147483645): a breakpoint.\n",
                 "  the log's last error: Leonida: unhandled exception 0x80000003 at image.dll+0x1234\n",
                 "  its pools that are full: POOL_A 45000/45000: the title stops at a breakpoint of its own when one is\n",
                 "The run reached 'scene' in 400 s: start 0.0 s.\n"]
        self.assertTrue(launcher.last_error_line(lines).startswith("its pools that are full: POOL_A 45000/45000"))
        self.assertTrue(launcher.last_error_line(lines[:2]).startswith("the log's last error: Leonida: unhandled"))
        self.assertEqual(launcher.last_error_line(["leonida.exe ended normally (code 0).\n"]), "")


class ThisPcTests(unittest.TestCase):
    # As FACTS_COMMAND printed it on the PC of 2026-12-01 (rounded).
    FACTS = {"cpu": "AMD Ryzen 7 5700X 8-Core Processor", "cores": 8, "threads": 16, "ram_gb": 31.9, "ram_free_gb": 16.9,
             "commit_limit_gb": 50.0, "commit_free_gb": 27.2, "page_auto": True,
             "page_files": [{"path": "C:\\pagefile.sys", "gb": 18.2}],
             "gpus": [{"name": "NVIDIA GeForce RTX 3060", "driver": "32.0.16.1074"}], "vram_gb": 12.0,
             "vram_used_gb": 1.8, "drives": [{"drive": "C:", "free_gb": 18.7, "gb": 222.7},
                                             {"drive": "D:", "free_gb": 41.4, "gb": 814.3}]}

    def facts(self, **changes):
        return dict(json.loads(json.dumps(self.FACTS)), **changes)

    def test_the_card_the_driver_and_the_memory_are_named(self):
        self.assertEqual(launcher.nvidia_driver("32.0.16.1074"), "610.74")
        self.assertEqual(launcher.nvidia_driver("31.0.15.5222"), "552.22")
        self.assertEqual(launcher.nvidia_driver("unknown"), "unknown")
        self.assertTrue(launcher.is_stable_card(self.FACTS))
        two = self.facts(gpus=[{"name": "Intel(R) UHD Graphics 770", "driver": "31.0.101.5186"},
                               {"name": "NVIDIA GeForce RTX 4060 Ti", "driver": "32.0.16.1074"}])
        self.assertEqual(launcher.main_card(two)["name"], "NVIDIA GeForce RTX 4060 Ti")
        self.assertFalse(launcher.is_stable_card(two))
        self.assertFalse(launcher.is_stable_card(None))
        text = launcher.facts_text(self.FACTS)
        self.assertIn("NVIDIA GeForce RTX 3060, 12 GB VRAM, driver 610.74", text)
        self.assertIn("AMD Ryzen 7 5700X 8-Core Processor (16 threads)", text)
        self.assertIn("RAM 32 GB, 16.9 free", text)
        self.assertIn("commit 27.2 free of 50.0 GB (page file 18.2 GB, system-managed)", text)
        self.assertEqual(launcher.facts_text(None), 'System information was not received')
        self.assertEqual(launcher.parse_facts(json.dumps(self.FACTS))["threads"], 16)
        self.assertIsNone(launcher.parse_facts("not json"))
        self.assertIsNone(launcher.parse_facts(""))

    def test_what_stands_in_the_way_of_a_start_is_said_before_it(self):
        options = settings(data_dir="D:\\LeonidaData")
        # Enough of everything but RAM for a start that never pages (as on that day's evening).
        calm = launcher.facts_warnings(self.FACTS, options)
        self.assertEqual(len(calm), 1, calm)
        self.assertIn("16.9 GB of RAM free of the desirable 17", calm[0])
        # The morning of the same day: 20.2 GB of commit free, and the run took 26.
        morning = launcher.facts_warnings(self.facts(commit_free_gb=20.2, ram_free_gb=18.7), options)
        self.assertEqual(len(morning), 1)
        self.assertIn("Little free commit", morning[0])
        self.assertIn("20.2 GB, the game needs about 27 GB", morning[0])
        self.assertIn("using 6.8 GB", morning[0])
        # Series X asks for more.
        self.assertIn("about 34 GB", launcher.facts_warnings(self.FACTS, options, "series-x")[0])
        tight = self.facts(ram_free_gb=4.0, vram_used_gb=7.0,
                           drives=[{"drive": "C:", "free_gb": 2.1}, {"drive": "D:", "free_gb": 3.0}])
        text = "\n".join(launcher.facts_warnings(tight, options))
        self.assertIn("Only 4.0 GB of RAM free", text)
        self.assertIn("Drive D: (cache and saves) has 3.0 GB free", text)
        self.assertIn("5.0 GB of video memory free of 12", text)
        self.assertEqual(launcher.facts_warnings(None, options), [])

    def test_the_data_folder_must_be_writable(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(launcher.data_dir_problem(os.path.join(tmp, "new", "data")), "")
            self.assertTrue(os.path.isdir(os.path.join(tmp, "new", "data")))
            self.assertEqual(os.listdir(os.path.join(tmp, "new", "data")), [])     # the probe is gone
            blocked = os.path.join(tmp, "file")
            Path(blocked).write_text("x", encoding="utf-8")
            self.assertIn("The data folder is not available", launcher.data_dir_problem(os.path.join(blocked, "data")))


class CacheTests(unittest.TestCase):
    def test_only_what_is_certainly_broken_is_found_and_it_is_moved_not_erased(self):
        with tempfile.TemporaryDirectory() as tmp:
            cache = Path(tmp, "data", "cache-2")
            (cache / "shaders" / "ab").mkdir(parents=True)
            (cache / "pipelines").mkdir()
            good = cache / "shaders" / "ab" / "entry.bin"
            empty = cache / "shaders" / "ab" / "empty.bin"
            cut = cache / "pipelines" / "host-pipelines.tmp"
            cut_named = cache / "pipelines" / "early-pipelines.txt.tmp-1234-7"
            fresh = cache / "pipelines" / "slow-pipelines.txt.tmp-99-1"
            new_empty = cache / "pipelines" / "warm-bad.txt"
            good.write_bytes(b"translated shader")
            empty.write_bytes(b"")
            cut.write_bytes(b"half a library")
            cut_named.write_bytes(b"half a list")
            fresh.write_bytes(b"being written now")
            new_empty.write_bytes(b"")
            now = 2_000_000_000.0
            for path in (good, empty, cut, cut_named):
                os.utime(path, (now - 7200, now - 7200))
            os.utime(fresh, (now - 5, now - 5))            # a write going on: left alone
            os.utime(new_empty, (now - 5, now - 5))        # just made, not yet written: left alone
            found = dict(launcher.damaged_cache_files(str(cache), now=now))
            self.assertEqual(set(found), {str(empty), str(cut), str(cut_named)})
            self.assertEqual(found[str(empty)], 'empty file')
            self.assertEqual(found[str(cut)], 'the remains of an interrupted write')
            self.assertEqual(launcher.cache_dir({"data_dir": str(Path(tmp, "data"))}), str(cache))
            outside = Path(tmp, "elsewhere.bin")
            outside.write_bytes(b"not the cache's")
            target, moved = launcher.quarantine(sorted(found) + [str(outside)], str(cache), stamp="20261201-180000")
            self.assertEqual(moved, 3)
            self.assertEqual(target, str(Path(tmp, "data", "cache-quarantine", "20261201-180000")))
            self.assertTrue(Path(target, "pipelines", "host-pipelines.tmp").is_file())      # kept, with its place
            self.assertTrue(Path(target, "shaders", "ab", "empty.bin").is_file())
            self.assertTrue(good.is_file() and fresh.is_file() and outside.is_file())       # untouched
            self.assertFalse(empty.exists() or cut.exists())
            self.assertEqual(launcher.damaged_cache_files(str(cache), now=now), [])
            self.assertEqual(launcher.damaged_cache_files(str(Path(tmp, "none"))), [])

    def test_the_newest_log(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertIsNone(launcher.newest_log(tmp))
            self.assertIsNone(launcher.newest_log(os.path.join(tmp, "none")))
            for name, stamp in (("play-1201-070421.log", 1000), ("play-1201-080415.log", 3000), ("other.txt", 9000)):
                Path(tmp, name).write_text("x", encoding="utf-8")
                os.utime(Path(tmp, name), (stamp, stamp))
            self.assertEqual(launcher.newest_log(tmp), os.path.join(tmp, "play-1201-080415.log"))


class ModsAndPicturesTests(unittest.TestCase):
    def test_list_and_toggle_mods(self):
        with tempfile.TemporaryDirectory() as tmp:
            mod = Path(tmp, "alpha")
            mod.mkdir()
            manifest = mod / "mod.json"
            manifest.write_text(json.dumps({"name": "Alpha", "archetype_swaps": [{"from": "a_b", "to": "c_d"}]}),
                                encoding="utf-8")
            Path(tmp, "broken").mkdir()
            Path(tmp, "broken", "mod.json").write_text("{", encoding="utf-8")
            Path(tmp, "notamod").mkdir()
            rows, errors = launcher.list_mods(tmp)
            self.assertEqual([(r["folder"], r["name"], r["enabled"], r["swaps"]) for r in rows],
                             [("alpha", "Alpha", True, 1)])
            self.assertEqual(len(errors), 1)
            launcher.set_mod_enabled(rows[0]["path"], False)
            self.assertFalse(json.loads(manifest.read_text(encoding="utf-8"))["enabled"])
            self.assertNotIn(b"\r", manifest.read_bytes())
            self.assertFalse(launcher.list_mods(tmp)[0][0]["enabled"])
            self.assertEqual(launcher.list_mods(os.path.join(tmp, "missing")), ([], []))

    def test_newest_picture(self):
        with tempfile.TemporaryDirectory() as tmp:
            old, new = Path(tmp, "a", "old.png"), Path(tmp, "b", "new.png")
            old.parent.mkdir()
            new.parent.mkdir()
            old.write_bytes(b"x")
            new.write_bytes(b"x")
            Path(tmp, "note.txt").write_bytes(b"x")
            os.utime(old, (1000, 1000))
            os.utime(new, (2000, 2000))
            self.assertEqual(launcher.newest_picture([tmp]), str(new))
            self.assertIsNone(launcher.newest_picture([os.path.join(tmp, "none")]))


if __name__ == "__main__":
    unittest.main()
