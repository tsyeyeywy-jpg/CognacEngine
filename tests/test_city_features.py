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


@unittest.skipUnless(FEATURES.is_file() and "city-ampere-fg" in
                     json.loads(FEATURES.read_text(encoding="utf-8-sig"))["features"],
                     "Point COGNAC_CITY_SOURCE at runtime-v1.4.0.3/runtime-src")
class CityFeatures(unittest.TestCase):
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
        self.declared = rt._ve_declared(str(path))
        self.ctx = SimpleNamespace(game_dir=lambda: str(path))
        self.assertIn("city-nr-ngx", self.declared)
        self.assertIn("reflex", self.declared)

    def start(self, safe=False, **config):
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
    Write-Output ("probe=" + (@{reflex=$env:COGNAC_REFLEX; nr=$env:COGNAC_NEURAL_RENDERING;
        ultimate=$env:COGNAC_REQUEST_ULTIMATE; vice=$env:COGNAC_REQUEST_VICE_CITY;
        warp=$env:COGNAC_FRAME_WARP; mfg=$env:COGNAC_MFG_UNLOCKER; extension=$env:COGNAC_MFG_UNLOCKER_DLL;
        fg=$env:COGNAC_FRAME_GENERATION; generator=$env:COGNAC_FRAME_GENERATOR; backend=$env:COGNAC_FG_BACKEND;
        menu=$env:COGNAC_MENU_LAYOUT} | ConvertTo-Json -Compress))
} finally { $runtimeLock.Dispose() }
""", encoding="utf-8-sig")
        cmd = self.runtime.command(self.ctx, self.record, False, safe=safe)
        self.assertEqual(Path(cmd["argv"][cmd["argv"].index("-File")+1]).resolve(), script)
        res = subprocess.run(cmd["argv"], cwd=path, capture_output=True, timeout=20, errors="replace")
        self.assertEqual(res.returncode, 0, res.stderr)
        return json.loads(res.stdout.split("probe=")[-1]), cmd["expected"]["env"]

    @unittest.skipUnless(os.name == "nt", "Windows PowerShell")
    def test_reflex_modes_reach_the_actual_launch_script(self):
        for mode in ("off", "on", "boost", "preset"):
            probe, expected = self.start(reflex=mode)
            self.assertEqual(probe["menu"], "compact")
            self.assertEqual(probe["reflex"], None if mode == "preset" else mode)
            self.assertEqual(probe["reflex"], expected.get("COGNAC_REFLEX"))

    def test_unsupported_hardware_and_missing_or_compat_only_model(self):
        def check(cls, upscaler="dlss"):
            return rt.features.availability(self.declared, {"upscaler": upscaler},
                {"root": str(self.root), "class": cls, "vendor": "nvidia"})["neural"]
        self.assertIn("openNR", check("rtx30")["reason"])
        self.assertIn("openNR", check("rtx40")["reason"])
        self.assertFalse(check("rtx20")["available"])
        self.assertFalse(check("rtx")["available"])
        self.assertFalse(check("rtx50")["available"])
        model = self.root / "bin/dlss-nr-compat/nvngx_dlssnr.dll"
        model.parent.mkdir(exist_ok=True)
        model.touch()
        self.assertFalse(check("rtx50")["available"])
        self.assertIn("DLSS", check("rtx50", "fsr")["reason"])
        self.assertTrue(check("rtx30")["available"])
        self.assertTrue(check("rtx40")["available"])
        self.declared.remove("city-nr-compat")
        self.assertIn("RTX 50", check("rtx30")["reason"])

    @unittest.skipUnless(os.name == "nt", "Windows PowerShell")
    def test_safe_start_and_fsr_disable_neural(self):
        # Empty sentinel for file presence in the launcher. The probe never loads a DLL.
        model = self.root / "bin/dlss/nvngx_dlssnr.dll"
        model.parent.mkdir(exist_ok=True)
        model.touch()
        for safe, scaler, expected in [(False, "dlss", "1"), (True, "dlss", "0"), (False, "fsr", "0")]:
            probe, _ = self.start(safe=safe, upscaler=scaler, neural="1", reflex="on")
            self.assertEqual(probe["nr"], expected)
            self.assertEqual(probe["reflex"], "on")

    @unittest.skipUnless(os.name == "nt", "Windows PowerShell")
    def test_store_requests_are_separate_from_profiles_and_off_in_safe_mode(self):
        self.ctx.read_json = lambda key, default: dict(ultimateEdition=True, viceCityPack=False) if key == "city-store" else default
        for safe in (False, True):
            probe, expected = self.start(safe=safe)
            self.assertEqual(probe["ultimate"], "0" if safe else "1")
            self.assertEqual(probe["vice"], "0")
            self.assertEqual(probe["ultimate"], expected["COGNAC_REQUEST_ULTIMATE"])
        self.ctx.read_json = lambda key, default: {"viceCityPack": True, "ultimateEdition": "true"}
        probe, _ = self.start()
        self.assertEqual((probe["ultimate"], probe["vice"]), ("0", "1"))

    @unittest.skipUnless(os.name == "nt", "Windows PowerShell")
    def test_compat_selection_reaches_city_without_the_blackwell_model(self):
        folder = self.root / "bin/dlss-nr-compat"
        folder.mkdir(exist_ok=True)
        (folder / "nvngx_dlssnr.dll").touch()
        probe, expected = self.start(neural="1")
        self.assertEqual(probe["nr"], "1")
        self.assertEqual(expected["COGNAC_NEURAL_RENDERING"], "1")

    @unittest.skipUnless(os.name == "nt", "Windows PowerShell")
    def test_verified_frame_warp_and_safe_mode(self):
        self.ctx.module = lambda _: SimpleNamespace(city_warp_hash=lambda *a, **k:"5"*64)
        probe, expected = self.start(frame_warp="1", fg="off")
        self.assertEqual((probe["warp"], expected["COGNAC_FRAME_WARP"]), ("1", "1"))
        self.assertEqual(self.start(frame_warp="1", fg="2x")[0]["warp"], "0")
        self.assertEqual(self.start(safe=True, frame_warp="1")[0]["warp"], "0")
        self.ctx.module = lambda _: SimpleNamespace(city_warp_hash=lambda *a, **k:None)
        self.assertEqual(self.start(frame_warp="1")[0]["warp"], "0")

    @unittest.skipUnless(os.name == "nt", "Windows PowerShell")
    def test_ampere_verified_extension_and_native_ada(self):
        ext = ROOT / "runtime/bin/mfg/MFGUnlocker.dll"
        if not ext.is_file():
            self.skipTest("Local optional graphics plugin is not installed")
        target = self.root / "bin/mfg/MFGUnlocker.dll"
        target.parent.mkdir(exist_ok=True)
        shutil.copyfile(ext, target)
        # Execution stops after PowerShell selects the files. No DLL is ever loaded.
        modules = SimpleNamespace(city_gpu=lambda *a:"rtx30", city_fg_ready=lambda *a:True)
        self.ctx.module = lambda _: modules
        choice = dict(fg="2x", fg_gen="dlss", mfg_unlocker="1")
        probe, expected = self.start(**choice)
        self.assertEqual((probe["fg"],probe["generator"],probe["backend"],probe["mfg"]),("2x","dlss","streamline","1"))
        self.assertEqual(Path(probe["extension"]), target)
        self.assertEqual(expected["COGNAC_MFG_UNLOCKER"], "1")
        for test in [dict(choice, safe=True),dict(choice,mfg_unlocker="0"),dict(fg="off")]:
            disabled, _ = self.start(**test)
            self.assertEqual((disabled["fg"],disabled["mfg"],disabled["extension"]),("off","0",None))
        target.write_bytes(b"damaged")
        self.assertEqual(self.start(**choice)[0]["fg"], "off")
        modules.city_gpu = lambda *a:"rtx40"
        native, _ = self.start(fg="2x", fg_gen="dlss")
        self.assertEqual((native["fg"],native["mfg"],native["backend"]),("2x","0","streamline"))
        modules.city_fg_ready = lambda *a:False
        self.assertEqual(self.start(fg="2x", fg_gen="dlss")[0]["fg"],"off")

    @unittest.skipUnless((ROOT / "runtime/cognac-runtime.json").is_file(), "No installed City")
    def test_starter_and_manifest_match_installed_city(self):
        for name in ("bin/launch.ps1", "cognac-features.json", "cognac-runtime.json"):
            self.assertEqual((ROOT / "runtime" / name).read_bytes(), (self.root / name).read_bytes())


if __name__ == "__main__":
    unittest.main()
