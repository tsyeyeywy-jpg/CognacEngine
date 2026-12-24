"""Exercise the local City starter with no game, user files, drivers or downloads."""
from pathlib import Path
from types import SimpleNamespace
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "launcher/cognac/backend"))
import runtimes as rt

CITY_SOURCE = Path(os.environ.get("COGNAC_CITY_SOURCE", ROOT / "runtime-src")).resolve()
PACKAGE = CITY_SOURCE / "package"
FEATURES = PACKAGE / "cognac-features.json"


class ConsoleProfiles(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="city smoke ")
        self.addCleanup(temp.cleanup)
        self.root = path = Path(temp.name) / "package"
        shutil.copytree(PACKAGE, path)
        self.settings = path / "cognac-settings.json"
        self.cfg = json.loads(self.settings.read_text(encoding="utf-8"))
        self.cfg.update(upscaler="dlss", menu_layout="compact")
        self.runtime = rt.CognacRuntime()
        self.record = {"path": str(path)}
        self.ctx = SimpleNamespace(game_dir=lambda: str(path))

    def start(self, **config):
        path = self.root
        self.settings.write_text(json.dumps(dict(self.cfg, **config)), encoding="utf-8")
        # Truncate the isolated copy before calling any native code. Capture the
        # final environment after both profile defaults and the launcher's -Set.
        (path / "game_scarlett_master.exe").touch()
        script = path / "bin/launch.ps1"
        prefix, found, _ = (PACKAGE / "bin/launch.ps1").read_text(encoding="utf-8-sig").partition("    $started = Get-Date")
        self.assertTrue(found)
        self.assertNotIn("& $cognacExe", prefix)
        script.write_text(prefix + """
    Write-Output ("probe=" + (@{output=$env:COGNAC_RESOLUTION; render=$env:COGNAC_UPSCALER_SCALE
        profile=$env:COGNAC_PROFILE_NAME; fg=$env:COGNAC_FRAME_GENERATION; seriesS=[bool]$SeriesS} | ConvertTo-Json -Compress))
} finally { $runtimeLock.Dispose() }
""", encoding="utf-8-sig")
        cmd = self.runtime.command(self.ctx, self.record, False, safe=False)
        self.assertEqual(Path(cmd["argv"][cmd["argv"].index("-File")+1]).resolve(), script)
        res = subprocess.run(cmd["argv"], cwd=path, capture_output=True, timeout=20, errors="replace")
        self.assertEqual(res.returncode, 0, res.stderr)
        return json.loads(res.stdout.split("probe=")[-1]), cmd["expected"]["env"]

    @unittest.skipUnless(os.name == "nt", "Windows PowerShell")
    def test_console_details_are_independent_of_display_and_scaling(self):
        import configparser
        for key, preset in (("series-s", "city-clear"), ("series-x", "series-x-performance"), ("ps5-pro", "ps5-pro")):
            v = dict(profile="console", console=key, output="1920x1080", scale="0.667", fg="off")
            probe, _ = self.start(**v)
            desc = self.runtime.describe(self.record)
            self.assertEqual(desc["console"], "series-s" if key == "series-s" else "series-x")
            self.assertEqual(desc["console_profile"], key)
            self.assertEqual(desc["render"], [1280, 720])
            self.assertEqual(probe["seriesS"], key == "series-s")
            self.assertEqual(probe["render"], "0.667")
            self.assertEqual(probe["output"], "1920x1080")
            self.assertEqual(probe["fg"], "off")
            self.assertEqual(rt.features.preset_file(v), "settings-"+preset+".ini")
            self.assertEqual(rt.features.arguments(v, str(self.root))[:2],["--console",desc["console"]])
            self.assertEqual((self.root / "data/7952987A/settings-ab.ini").read_bytes(),
                             (self.root / "tools/presets" / rt.features.preset_file(v)).read_bytes())
        pro = configparser.ConfigParser()
        pro.read(self.root / "data/7952987A/settings-ab.ini", encoding="utf8")
        self.assertEqual(len(pro["untested"]), 47)
        self.assertEqual(pro["untested"]["bvh_quality"], "ultra")
        self.assertEqual(pro["untested"]["vehicle_texture_limit"], "ultra")
        self.assertEqual(probe["profile"], "PS5-Pro")

    def test_quality_changes_keep_the_selected_console(self):
        from unittest.mock import patch
        self.ctx.can_run, self.ctx.isolated = False, True
        with patch.object(rt, "active", return_value=dict(self.record, adapter="cognac-package")):
            for console in ("series-s","series-x","ps5-pro"):
                rt._ve_settings(self.ctx,dict(profile="console", console=console),force=True)
                for scale in ("0.42","0.5","0.58","0.667","1"):
                    data=rt._ve_settings(self.ctx,dict(scale=scale),force=True)
                    self.assertEqual((data["values"]["console"], data["values"]["scale"]), (console, scale))
                    self.assertFalse(data["native_series_x"])
        (self.root / "tools/presets/settings-ps5-pro.ini").unlink()
        self.assertNotIn("ps5-pro", rt._ve_choices(self.root)["console"])
        self.assertNotIn("ps5-pro", rt.features.base_choices(rt._VE_ALLOWED, None)["console"])
