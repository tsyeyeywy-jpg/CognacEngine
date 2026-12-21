"""Appearance, profile folders, automatic components and their switches. No game or network."""
import importlib.util
from pathlib import Path
import hashlib
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch
from types import SimpleNamespace

BACK = Path(__file__).resolve().parents[1] / "launcher/cognac/backend"


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, BACK / filename)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


if "cognac_common" not in sys.modules:
    load("cognac_common", "common.py")
a = load("custom_appearance", "appearance.py")
c = load("custom_components", "components.py")


class Customization(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.active = self.root / "city/bin"
        self.active.mkdir(parents=True)
        self.store = {}
        self.game = ""
        self.ctx = SimpleNamespace(settings_dir=str(self.root / "config"), can_run=True, isolated=False,
            read_json=self.store.get, write_json=self.store.__setitem__, changed=lambda *a:None,
            require_no_game=lambda _:None, game_dir=lambda: self.game, jobs=SimpleNamespace(running=lambda:False),
            update_settings=lambda game_dir:setattr(self, "game", game_dir), transfers=True,
            core=SimpleNamespace(game_exe_present=lambda path:(Path(path)/"local-fixture").is_file(), EXPECTED_EXE="local-fixture"))

    def test_theme_colour_and_shape(self):
        prefs=a.normalise({"theme":"vice","button_shape":"pill","button_fill":"outline","button_color":"#23DABC"})
        view=a.look(prefs)
        self.assertEqual([view[k] for k in ("theme","button_shape","button_fill","button_color")],
                         ["vice","pill","outline","#23dabc"])
        for key,value in [("theme","random"),("custom_color","black"),("button_color","#fff"),("button_shape","?")]:
            with self.assertRaises(a.ApiError): a.set_prefs(self.ctx,{key:value})
        self.assertFalse(self.store)

    def test_profiles_cannot_accept_a_path_from_browser(self):
        standard,ultimate=self.root/"one",self.root/"two"
        for folder in [standard,ultimate]:
            folder.mkdir()
            (folder/"local-fixture").touch()
        self.game=str(standard)
        values=dict(ultimateEdition=True,viceCityPack=True)
        answer=a.editions(self.ctx,dict(values,action="select",path=str(ultimate)))
        self.assertNotIn("ultimate-vice",answer["folders"])
        self.assertEqual(self.game,str(standard))
        self.ctx.pick_folder=lambda *args:str(ultimate)
        a.editions(self.ctx,dict(values,action="pick"))
        self.assertEqual(self.game,str(ultimate))
        a.editions(self.ctx,dict(action="select",ultimateEdition=False,viceCityPack=False))
        self.assertEqual(self.game,str(standard))
        a.editions(self.ctx,dict(values,action="select"))
        self.assertEqual(self.game,str(ultimate))
        a.editions(self.ctx,dict(values,action="unbind"))
        self.assertEqual(self.game,str(ultimate))
        self.assertNotIn("ultimate-vice",a.editions(self.ctx)["folders"])

    def test_profiles_missing_installation(self):
        self.ctx.pick_folder=lambda *args:str(self.root/"absent")
        with self.assertRaises(a.ApiError):
            a.editions(self.ctx,dict(ultimateEdition=True,viceCityPack=False,action="pick"))
        self.assertFalse(self.store)
        self.assertEqual(self.game,"")

    def test_isolated_package_is_not_loaded_from_bin(self):
        src = self.root / "file"
        src.write_bytes(b"test library")
        item=dict(folder="isolated", files=[dict(path="lib.dll",sha=hashlib.sha256(src.read_bytes()).hexdigest())],
                  optional=True,title="Test",description="Test",archive={"url":"https://example.invalid"})
        with patch.dict(c.CATALOG,{"mock":item}):
            self.assertFalse(c.stored(self.ctx,"mock"))
            c.library_install(self.ctx,"mock",[(Path("isolated/lib.dll"),src)],{})
            self.assertTrue(c.stored(self.ctx,"mock")["ok"])
            self.assertFalse((self.active/"isolated/lib.dll").exists())
            (c.library_path(self.ctx,"mock")/"isolated/lib.dll").write_bytes(b"changed")
            self.assertFalse(c.stored(self.ctx,"mock"))

    def test_switches_and_frames(self):
        values={"upscaler":"dlss","fg":"off"}
        info=dict(values=values,upscalers=["dlss","fsr","off"],fg=["off","2x"],
                  choices={"upscaler":["dlss","fsr","off"],"fg":["off","2x"]})
        rt=SimpleNamespace(_lock=threading.RLock(),cognac_info=lambda ctx:info,
                           _ve_settings=lambda ctx,patch:values.update(patch))
        self.ctx.module=lambda name:rt if name=="runtimes" else None
        def change(key,enabled,control="upscaler"):
            return c.toggle(self.ctx,dict(id=key,enabled=enabled,control=control,root=str(self.active)))
        with patch.object(c,"base",return_value=self.active),patch.object(c,"listing",return_value={}), \
             patch.object(c,"inspect",return_value={"ok":True}) as status:
            change("fsr",True)
            self.assertEqual(values["upscaler"],"fsr")
            change("fsr",True,"frames")
            change("dlss",True)
            self.assertEqual(c.required(self.ctx),["agi","sdl","dlss","fsr"])
            change("dlss",False)
            self.assertEqual(values,{"upscaler":"off","fg":"off"})
            change("fsr",True,"frames")
            self.assertEqual(values,{"upscaler":"fsr","fg":"2x"})
            with self.assertRaises(c.Error): change("xess",True)
            status.return_value={"ok":False}
            with self.assertRaises(c.Error): change("dlss",True)
            self.assertEqual(values["upscaler"],"fsr")

    def test_ampere_one_control_requires_complete_bundle_and_resets(self):
        values = dict(fg="off", upscaler="off", fg_gen="auto", mfg_unlocker="0")
        info = dict(features=["city-streamline","city-ampere-fg","mfg-unlocker","fg-dlss"], values=values,
                    choices={"fg":["off","2x"],"fg_gen":["auto","dlss"],"mfg_unlocker":["0","1"]})
        hw = SimpleNamespace(adapter=lambda ctx:dict(vendor="nvidia",architecture="ampere",class_source="nvml",**{"class":"rtx30"}))
        rt = SimpleNamespace(_lock=threading.RLock(),cognac_info=lambda ctx:info,
                             _ve_settings=lambda ctx,patch:values.update(patch))
        self.ctx.module=lambda name:dict(runtimes=rt,hardware=hw).get(name)
        body=dict(root=str(self.active),id="sl",control="dlss_fg",enabled=True)
        with patch.object(c,"base",return_value=self.active), patch.object(c,"listing",return_value={}), \
             patch.object(c,"inspect",side_effect=lambda root,k: {"ok": k!="mfg"}) as lookup:
            with self.assertRaises(c.Error): c.toggle(self.ctx,body)
            self.assertEqual(values["fg"],"off")
            lookup.side_effect=None
            lookup.return_value={"ok":True}
            c.toggle(self.ctx,body)
            self.assertEqual(values,dict(fg="2x",fg_gen="dlss",mfg_unlocker="1",upscaler="dlss"))
            c.toggle(self.ctx,dict(body,enabled=False))
            self.assertEqual(values,dict(fg="off",fg_gen="auto",mfg_unlocker="0",upscaler="dlss"))

    def test_frame_report_uses_observed_result_only(self):
        machine = load("custom_machine", "machine.py")
        log = "Cognac build 1.4.0.3\ndlss           frame generation by DLSS available: 2x\n"
        self.assertNotIn("streamline",machine.parse_log(log)["frame_generation"])
        log += "city-dlss-fg   presented-extra\n"
        self.assertTrue(machine.parse_log(log)["frame_generation"]["streamline"]["presented"])
        log += "city-dlss-fg   no-extra\r\n"
        self.assertFalse(machine.parse_log(log)["frame_generation"]["streamline"]["presented"])

    def test_auto_does_not_overwrite_changed_files(self):
        existing=self.active/"SDL3.dll"
        existing.write_bytes(b"my changes")
        new=self.root/"offer"
        new.write_bytes(b"replacement")
        self.ctx.module=lambda name:None
        with patch.object(c,"base",return_value=self.active):
            with self.assertRaises(c.Error):
                c.commit_packages(self.ctx,self.active,["sdl"],[(Path("SDL3.dll"),new)])
        self.assertEqual(existing.read_bytes(),b"my changes")

    def test_auto_is_scoped_to_the_selected_build(self):
        self.ctx.update_json=lambda key,d,fn:self.store.__setitem__(key,fn(self.store.get(key,d)))
        with patch.object(c,"base",return_value=self.active):
            c.setup(self.ctx,dict(id="auto",root=str(self.active),enabled=True))
            self.assertTrue(c.auto_enabled(self.ctx,self.active))
            self.assertFalse(c.auto_enabled(self.ctx,self.root/"other/bin"))
            with self.assertRaises(c.Error):
                c.setup(self.ctx,dict(id="auto",root=str(self.root/"other/bin"),enabled=False))

if __name__=="__main__":
    unittest.main()
