#!/usr/bin/env python3
"""Cognac Launcher in preview with a made-up PC and a made-up runtime package: for looking at the pages and taking
screenshots without the game, without a runtime and without this PC's own hardware.

    python -I launcher\\cognac\\tools\\preview.py --hardware rtx3060 --port 8791
    python -I launcher\\cognac\\tools\\preview.py --hardware rtx4060 --port 8792

then open http://127.0.0.1:<port>/#/tuning (and #/system, #/graphics, #/components, #/settings). Ctrl+C ends it and
removes its temp folder.

What it makes, all in one temp folder (nothing of yours is read or written): a settings folder of its own; a "game"
folder with a few bytes named like the game's executable; a runtime package (tools/fixtures.py fake_package: the
shipped bin\\launch.ps1 and option files, and PE headers in place of Cognac.exe, which cannot run). The launcher is
started with --no-run (nothing is ever started) and --hardware-fixture (the pages say that the hardware is test
data). Standard library only.

    --hardware NAME     the made-up PC (--list names them; default rtx3060)
    --settings WHICH    owner: the reference mode (metro, 2560x1440, 0.667, DLSS K, cap 120); shipped: the package's
                        own file (clear, 1920x1080). Default: owner
    --features WHICH    shipped (what runtime-src\\package\\cognac-features.json declares; default), all, none, or
                        names separated by commas
    --no-dlss           the package has no DLSS library: the warning before a start
    --libraries DIR     copy the real DLSS and FSR libraries from the bin\\ folder of an installed Cognac runtime
                        (DIR is only read): they then pass the launcher's SHA-256 check. Without it the package's
                        libraries are a few made-up bytes, and the pages rightly say that they did not pass
    --lang CODE         the interface's language (ru by default; en)
    --set KEY=VALUE     a value of the made-up package's cognac-settings.json, as often as needed (a preview cannot
                        save, so what a page should show is put into the file beforehand), e.g.
                        --set upscaler_sharpener=rcas --set frame_warp=1
    --next              a second package beside it, "Cognac Next", marked experimental, declaring every feature
    --port N            default 8791
"""
from __future__ import annotations

import argparse
import importlib.util
import json
import os
import shutil
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
COGNAC = os.path.dirname(HERE)

OWNER = {"profile": "metro", "console": "series-s", "output": "2560x1440", "scale": "0.667", "mode": "borderless",
         "hdr": "0", "vsync": "0", "tearing": "1", "cap": "120", "pacing": "0", "upscaler": "dlss", "preset": "K",
         "sharp": "0.4", "fg": "off", "af": "16x", "controls": "mnk", "prompts": "auto", "triggers": "1", "mods": "1",
         "intro": "0", "mips": "2560", "warm": "1"}


def load(name: str, path: str):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def main(argv: list[str] | None = None) -> int:
    fixtures = load("cognac_fixtures", os.path.join(HERE, "fixtures.py"))
    ap = argparse.ArgumentParser(description="Cognac Launcher preview with made-up hardware and a made-up package.")
    ap.add_argument("--hardware", default="rtx3060", choices=sorted(fixtures.FIXTURES))
    ap.add_argument("--settings", default="owner", choices=("owner", "shipped"))
    ap.add_argument("--features", default="shipped")
    ap.add_argument("--no-dlss", action="store_true")
    ap.add_argument("--libraries", default=None, metavar="DIR")
    ap.add_argument("--lang", default="ru", choices=("ru", "en"))
    ap.add_argument("--set", action="append", default=[], metavar="KEY=VALUE")
    ap.add_argument("--next", action="store_true")
    ap.add_argument("--port", type=int, default=8791)
    ap.add_argument("--list", action="store_true")
    args = ap.parse_args(argv)
    if args.list:
        for name, entry in sorted(fixtures.FIXTURES.items()):
            print(f"{name:16} {entry['title']}")
        return 0
    server = load("cognac_server", os.path.join(COGNAC, "server.py"))
    common = sys.modules["cognac_common"]
    features = common.load_by_path("cognac_features", os.path.join(COGNAC, "backend", "features.py"))
    if args.features == "shipped":
        declared = features.read_features(fixtures.PACKAGE)["features"]
    elif args.features == "all":
        declared = sorted(features.FEATURES)
    elif args.features == "none":
        declared = None
    else:
        declared = [name.strip() for name in args.features.split(",") if name.strip()]
    tmp = tempfile.mkdtemp(prefix="cognac-preview-")
    try:
        game = fixtures.fake_game(os.path.join(tmp, "Game"))
        libraries = ("fsr\\amd_fidelityfx_loader_dx12.dll",) + (() if args.no_dlss else ("dlss\\nvngx_dlss.dll",))
        held = dict(OWNER)
        if args.settings == "shipped":
            with open(os.path.join(fixtures.PACKAGE, "cognac-settings.json"), encoding="utf-8-sig") as f:
                held = json.load(f)
        for word in args.set:
            key, _sep, value = word.partition("=")
            held[key.strip()] = value.strip()
        root = fixtures.fake_package(os.path.join(tmp, "Cognac"), features=declared, files=libraries, settings=held)
        if args.libraries:
            # The real libraries of an installed runtime, copied (the folder given is only read).
            for rel in (("dlss", "nvngx_dlss.dll"), ("fsr", "amd_fidelityfx_loader_dx12.dll"),
                        ("fsr", "amd_fidelityfx_upscaler_dx12.dll"), ("fsr", "amd_fidelityfx_framegeneration_dx12.dll")):
                source = os.path.join(args.libraries, "bin", *rel)
                if os.path.isfile(source) and not (args.no_dlss and rel[0] == "dlss"):
                    os.makedirs(os.path.join(root, "bin", rel[0]), exist_ok=True)
                    shutil.copyfile(source, os.path.join(root, "bin", *rel))
        settings = os.path.join(tmp, "settings")
        ctx = common.Context(repo=os.path.dirname(os.path.dirname(COGNAC)), settings_dir=settings, can_run=False)
        ctx.update_settings(game_dir=game)
        ctx.write_json("appearance", {"language": args.lang})
        if args.next:
            other = fixtures.fake_package(os.path.join(tmp, "Cognac Next"), features=sorted(features.FEATURES),
                                          label="Cognac Next", experimental=True, files=libraries, settings=OWNER,
                                          build="Cognac Next v0.0.0.0 - Fixture (made up)")
            runtimes = common.load_by_path("cognac_runtimes", os.path.join(COGNAC, "backend", "runtimes.py"))
            runtimes.remember(ctx, runtimes.identify(other), "preview")
        print(f"cognac preview: made-up PC «{fixtures.FIXTURES[args.hardware]['title']}», package {root}", flush=True)
        print(f"cognac preview: open http://127.0.0.1:{args.port}/#/tuning", flush=True)
        return server.main(["--no-run", "--no-window", "--port", str(args.port), "--settings-dir", settings,
                            "--runtime", root, "--hardware-fixture", args.hardware])
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
