"""Offline migration of the City libraries only. Never scan a game directory or run a donor executable."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
BACKEND = ROOT / "launcher/cognac/backend"


def load(name):
    spec = importlib.util.spec_from_file_location("cognac_" + name, BACKEND / (name + ".py"))
    mod = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = mod
    spec.loader.exec_module(mod)
    return mod


def migrate(donor, agility, amd, apply=False):
    load("common")
    c = load("components")
    updates = load("updates")
    target = ROOT / "runtime/bin"
    if c.sha(target / "Cognac.exe") not in {"94ad294b7a4fdb47ebf05319073549c7acb82110f4cf33dd13103f7660718904","88747c21d6cf6fff364f207e12cb5567103e272782f666c16d661063af7ddc78","17c9be94b10294d79c1b6fb7aaac04158598a99851e8519edd601148f27611a2","ea6e72d24e17a4ecb44504811ba1ab98a16e7ff736507265fdb5a5804965df89"}:
        raise ValueError("This migration is scoped to known Cognac City 1.4.0.x binaries")
    if c.sha(agility) != c.CATALOG["agi"]["archive"]["digest"]:
        raise ValueError("Agility SDK archive differs")
    sums = {line[66:]: line[:64] for line in (donor / "bin/SHA256SUMS.txt").read_text().splitlines()}
    plan = []
    with tempfile.TemporaryDirectory(dir=target.parent) as stage, zipfile.ZipFile(agility) as sdk:
        def verified(rel, data, digest, signer=None):
            out = Path(stage) / rel
            out.parent.mkdir(exist_ok=True, parents=True)
            out.write_bytes(data)
            if c.sha(out) != digest:
                raise ValueError(rel)
            if signer:
                mark = c.authenticode.signature(out)
                if (mark["state"], mark["signer"], c.authenticode.described(out)["machine"]) != ("valid", signer, "x64"):
                    raise ValueError((rel, mark))
            place = c.within(target, rel)
            if place.exists():
                if c.sha(place) != digest:
                    raise ValueError("Refusing to replace " + str(place))
                print("same", rel)
                return
            print("add", rel, digest)
            plan.append((rel, out))

        for key in ("agi", "dlss", "fsr"):
            item = c.CATALOG[key]
            for f in item["files"]:
                if f.get("debug"):
                    continue
                rel = Path(item["folder"]) / f["path"]
                if rel.suffix == ".dll":
                    src = Path("bin") / ("streamline" if key == "dlss" else item["folder"]) / f["path"]
                    if sums.get(src.as_posix()) != f["sha"]:
                        raise ValueError(src)
                    verified(rel, c.within(donor, src).read_bytes(), f["sha"], item["signer"])
                else:
                    verified(rel, sdk.read(f["member"]), f["sha"])
        verified(Path("fsr/LICENSE.md"), amd.read_bytes(),
                 "410f9c138e766e846acf2dc93db768198def0293a017d7e3296815b451688dbe")
        verified(Path("dlss/nvngx_dlss.license.txt"), (donor/"bin/streamline/nvngx_dlss.license.txt").read_bytes(),
                 "3027f23ca5a46dd9cb8183fbd522983a86f64d7daac5982912bf9f214671f294")
        if apply:
            with updates.runtime_lock(target.parent):
                if any(c.within(target, p).exists() for p, _ in plan):
                    raise ValueError("Folder changed while verifying")
                c.commit(target, plan, Path(stage) / "backup")
        print("Installed" if apply else "Dry run", len(plan))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("donor", "agility", "amd"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--apply", action="store_true")
    migrate(**vars(parser.parse_args()))
