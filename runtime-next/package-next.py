"""Stage the Cognac Next runtime package from a finished build. Reads files only; starts nothing.

    python -I -X utf8 package-next.py --out <empty or absent folder>      stage the package
    python -I -X utf8 package-next.py --presets <Cognac package's tools\\presets>
                                                                          write package\\tools\\presets anew, in
                                                                          VODKA's key names (run from this folder)
    python -I -X utf8 package-next.py --check <staged folder>             every file against its SHA256SUMS.txt

The package has the shape of the stable Cognac runtime's (runtime-src\\package-city.py, package\\): bin\\Cognac.exe,
bin\\launch.ps1, bin\\shader-replace, tools\\presets, cognac-settings.json, cognac-runtime.json, BUILD.txt and
SHA256SUMS.txt, with cognac-features.json (what this runtime can do), LICENSE, UPSTREAM-VODKA.md and VODKA's own
README and CHANGELOG. It holds no NVIDIA, AMD, Intel or Microsoft library and no game file: bin\\D3D12, bin\\dlss,
bin\\fsr, bin\\streamline and bin\\xess come from the launcher's Components page (README.md of the package).

The program is target\\release\\Cognac.exe and the replacement shaders target\\shader-replace, as build-next.ps1
leaves them: `cargo build --locked --release -p larp --bin Cognac` with the compiler flags of VODKA's own published
builds (target-cpu=x86-64-v3, fat LTO, one codegen unit). A program that is not an x86-64-v3 build is refused
unless --baseline says it is meant so, and so is one that names a folder of the builder's user. Standard library only.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
PACKAGE = ROOT / "package"
BASE = "VODKA v0.7.4"
BASE_COMMIT = "18b1fcf3b8c035ccab46975557cbe4fde0d71f6b"
UPSTREAM = "https://github.com/skuza-oss/vodka"
# What a runtime's program must hold for the Cognac launcher to take it (launcher/cognac/backend/runtimes.py:
# CLI_MARKERS and CognacRuntime.BRAND), and what says which build it is.
MARKERS = (b"pass --execute to start the title", b"--execute", b"series-s", b"series-x", b"Cognac build",
           b"Cognac Next (experimental)", b"VODKA-BUILD-ID:")
# What the program holds when it was compiled for x86-64-v3 (apps/larp/src/main.rs), as build-next.ps1 compiles it
# and as VODKA's own published builds are (scripts/build-release.ps1).
V3_MARK = b"VODKA-CPU:x86-64-v3;"
FLAGS_V3 = "target-cpu=x86-64-v3 (needs a CPU with AVX2), fat LTO, one codegen unit: the flags of VODKA's published builds"
FLAGS_BASELINE = "the baseline x86-64 target (not the x86-64-v3 of VODKA's published builds), fat LTO, one codegen unit"
SHADER_NAME = re.compile(r"[0-9a-f]{16}\.(compute|pixel|vertex|mesh)\.(dxil|views|interface|cbvs|srvs|tsrvs|tuavs)")
OD_SHADER = "nvidia-od/191ecaed66eea3b1.compute.dxil"
# The package's own files (package\), as they go into it.
COPIED = ("bin/launch.ps1", "cognac-settings.json", "cognac-runtime.json", "cognac-features.json", "README.md",
          "tools/import-saves.ps1", "tools/presets/settings-city-v2.ini", "tools/presets/settings-city-clear.ini",
          "tools/presets/settings-metro.ini")
# From the source tree: the licence, the statement of what this is, and the notices of what is compiled in.
FROM_TREE = {
    "LICENSE": "LICENSE",
    "UPSTREAM-VODKA.md": "UPSTREAM-VODKA.md",
    "docs/VODKA-README.md": "README.md",
    "docs/VODKA-CHANGELOG.md": "CHANGELOG.md",
    "licenses/D3D12MA-LICENSE.txt": "crates/larp-gpu/d3d12ma/LICENSE.txt",
    "licenses/D3D12MA-NOTICES.txt": "crates/larp-gpu/d3d12ma/NOTICES.txt",
    "licenses/VI-Ultrawide-CREDITS.txt": "crates/larp-ultrawide/CREDITS.txt",
    "licenses/libdeflate-COPYING.txt": "third-party/libdeflate-1.27/COPYING",
    "licenses/opus-COPYING.txt": "third-party/opus-1.5.2/COPYING",
    "licenses/opus-AUTHORS.txt": "third-party/opus-1.5.2/AUTHORS",
}
# The Cognac runtime's names of title options beside VODKA's (runtime-src/crates/larp-game/src/settings.rs,
# RENAMED_KEYS: Cognac renamed these keys, VODKA keeps the older names).
COGNAC_TO_VODKA = {
    "object_detail_distance": "lod_scale", "texture_distance_all": "tex_lod_scale_global",
    "texture_distance_high_mat": "tex_lod_scale_mat_high", "texture_distance_medium_mat": "tex_lod_scale_mat_med",
    "texture_distance_low_mat": "tex_lod_scale_mat_low", "texture_distance_buildings": "tex_lod_scale_buildings",
    "texture_distance_objects": "tex_lod_scale_objects", "texture_distance_hd_models": "tex_lod_scale_hd",
    "texture_distance_lone_hd": "tex_lod_scale_orphan_hd", "texture_distance_distant": "tex_lod_scale_lod",
    "texture_distance_far_1": "tex_lod_scale_slod1", "texture_distance_far_2": "tex_lod_scale_slod2",
    "texture_distance_far_3": "tex_lod_scale_slod3", "texture_distance_far_4": "tex_lod_scale_slod4",
    "texture_upgrades_a_frame": "max_tex_upgrades_per_frame", "decoration_texture_shift": "decoration_resolution_shift",
    "texture_level_bias": "manual_mip_bias", "people_texture_limit": "ped_max_texture_quality",
    "people_props_texture_limit": "ped_prop_max_texture_quality", "vehicle_texture_limit": "vehicle_max_texture_quality",
    "weapon_texture_limit": "weapon_max_texture_quality",
}
# Values that mean another thing here: the sharpening strength is NIS's in the Cognac runtime and RCAS's in VODKA,
# and by measurement RCAS 1 (its full lobe) sharpens about as NIS 0.4 does; RCAS 0.4 is visibly softer.
OTHER_SCALE = {("upscaler_sharpening", "0.4"): "1"}
PRESETS = ("settings-city-v2.ini", "settings-city-clear.ini", "settings-metro.ini")


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def checksums(files: dict) -> bytes:
    return "".join(f"{digest(data)}  {name}\n" for name, data in sorted(files.items())).encode()


# ---------------------------------------------------------------- the title's options, in VODKA's names

def vodka_keys() -> dict:
    """{key: [the values settings.ini takes for it]} of this tree's crates/larp-game/src/settings.rs."""
    text = (ROOT / "crates/larp-game/src/settings.rs").read_text(encoding="utf-8")
    named = {name: re.findall(r'c\("([^"]+)"', body)
             for name, body in re.findall(r"(?s)const ([A-Z_0-9]+): &\[Choice\] = &\[(.*?)\];", text)}

    def values(expr: str) -> list:
        return re.findall(r'c\("([^"]+)"', expr) if expr.startswith("&[") else named[expr]

    keys = {}
    for key, expr in re.findall(r'(?s)untested\(\s*"([a-z0-9_]+)",\s*"[^"]*",\s*"(?:[^"\\]|\\.)*",\s*0x[0-9a-f]+,'
                                r"\s*Kind::\w+,\s*(&\[.*?\]|[A-Z_0-9]+),\s*When::", text):
        keys[key] = values(expr)
    for key, expr in re.findall(r'(?s)Setting \{\s*key: "([a-z0-9_]+)",.*?choices: (&\[.*?\]|[A-Z_0-9]+),\s*when:',
                                text):
        keys[key] = values(expr)
    if len(keys) < 100 or "manual_mip_bias" not in keys or "frame_warp" not in keys:
        raise ValueError("crates/larp-game/src/settings.rs is not read as expected")
    return keys


def translate_preset(text: str, keys: dict) -> tuple[str, list, list]:
    """(the preset in VODKA's key names, [(Cognac key, VODKA key)] renamed, [line] left out with the reason)."""
    out, renamed, dropped = [], [], []
    for line in text.splitlines():
        found = re.fullmatch(r"\s*([a-z0-9_]+)\s*=\s*(\S.*?)\s*", line)
        if not found:
            out.append(line)
            continue
        key, value = found.groups()
        name = COGNAC_TO_VODKA.get(key, key)
        if name not in keys:
            dropped.append(f"{key} = {value}: VODKA v0.7.4 has no such key")
            out.append(f"; {key} = {value}    (not a key of VODKA v0.7.4: left out)")
        elif value.lower() not in [v.lower() for v in keys[name]] + ["default"]:
            dropped.append(f"{key} = {value}: not a value of {name} ({', '.join(keys[name])})")
            out.append(f"; {key} = {value}    ({name} takes {', '.join(keys[name])}: left out)")
        else:
            if name != key:
                renamed.append((key, name))
            if (name, value) in OTHER_SCALE:
                out.append(f"; RCAS here: {OTHER_SCALE[name, value]} is about the Cognac runtime's {value} (NIS), {value} would be softer.")
            out.append(f"{name} = {OTHER_SCALE.get((name, value), value)}")
    return "\n".join(out) + "\n", renamed, dropped


def write_presets(source: Path) -> int:
    keys = vodka_keys()
    for name in PRESETS:
        text = (source / name).read_text(encoding="utf-8")
        translated, renamed, dropped = translate_preset(text, keys)
        head = (f"; Cognac Next: the Cognac package's tools\\presets\\{name}, its title options in the key names of\n"
                f"; {BASE} (written by package-next.py --presets; {len(renamed)} keys renamed, {len(dropped)} left out).\n")
        (PACKAGE / "tools/presets" / name).write_bytes((head + translated).encode("utf-8"))
        print(f"{name}: {len(renamed)} renamed ({', '.join(f'{a} -> {b}' for a, b in renamed) or 'none'}); "
              f"left out: {'; '.join(dropped) or 'none'}")
    return 0


# ---------------------------------------------------------------- the package

def retired() -> set:
    """The replacements VODKA's own packager leaves out (scripts/build-release.ps1 reads the same list)."""
    text = re.sub(r"(?m)//.*$", "", (ROOT / "crates/larp-gpu/src/retired_shaders.rs").read_text(encoding="utf-8"))
    blocks = re.findall(r"(?ms)^[ \t]*const RETIRED:\s*&\[&str\]\s*=\s*&\[(.*?)\];", text)
    if len(blocks) != 1:
        raise ValueError("expected one RETIRED list in retired_shaders.rs")
    names = set()
    for entry in filter(None, (part.strip() for part in blocks[0].split(","))):
        found = re.fullmatch(r'"([0-9a-f]{16}\.(?:compute|pixel|vertex|mesh))"', entry)
        if not found:
            raise ValueError(f"unexpected RETIRED entry {entry}")
        names.add(found.group(1))
    return names


def shader_files() -> dict:
    """{name under bin/shader-replace: bytes}: every source of shaders\\replace compiled, the retired ones left out."""
    folder = ROOT / "target/shader-replace"
    left_out = retired()
    files = {}
    for source in sorted((ROOT / "shaders/replace").iterdir()):
        if source.suffix not in (".hlsl", ".views", ".interface", ".cbvs", ".srvs", ".tsrvs", ".tuavs"):
            continue
        if source.stem in left_out:
            continue
        name = source.with_suffix(".dxil").name if source.suffix == ".hlsl" else source.name
        if not SHADER_NAME.fullmatch(name):
            raise ValueError(f"unexpected replacement name {name}")
        built = folder / name
        data = built.read_bytes()
        if source.suffix == ".hlsl":
            if len(data) < 32 or data[:4] != b"DXBC":
                raise ValueError(f"{built} is not a compiled shader container")
            if built.stat().st_mtime < source.stat().st_mtime:
                raise ValueError(f"{built} is older than its source: build again")
        elif data != source.read_bytes():
            raise ValueError(f"{built} differs from its source: build again")
        files[name] = data
    od = (folder / OD_SHADER).read_bytes()
    if od == files[OD_SHADER.split("/")[1]]:
        raise ValueError(f"{OD_SHADER} equals the optimised shader: build again")
    files[OD_SHADER] = od
    return files


def program(baseline: bool = False) -> bytes:
    exe = (ROOT / "target/release/Cognac.exe").read_bytes()
    missing = [marker.decode() for marker in MARKERS if marker not in exe]
    if missing:
        raise ValueError(f"target/release/Cognac.exe lacks {missing}: not this tree's Cognac program")
    if V3_MARK not in exe and not baseline:
        raise ValueError("target/release/Cognac.exe is not an x86-64-v3 build: build it with build-next.ps1 "
                         "(--baseline stages a program for the baseline x86-64 target, and says so in BUILD.txt)")
    found = local_paths("bin/Cognac.exe", exe)
    if found:
        raise ValueError(f"target/release/Cognac.exe names a folder of the builder's user ({', '.join(found[:3])}): "
                         "build it with build-next.ps1, which keeps such names out of the program")
    return exe


def build_id(exe: bytes) -> str:
    found = re.search(rb"VODKA-BUILD-ID:([0-9A-Za-z._-]{1,80});", exe)
    return found.group(1).decode() if found else "unknown"


def local_paths(name: str, data: bytes) -> list:
    """Paths of the builder's own profile left in a file (the stable package's packager refuses them)."""
    return sorted({m.group(0).decode("ascii", "replace")[:80]
                   for m in re.finditer(rb"[A-Za-z]:[\\/][Uu]sers[\\/][^\\/\x00\"']{1,40}", data.replace(b"\0", b""))})


def stage(out: Path, baseline: bool = False) -> int:
    if out.exists() and any(out.iterdir()):
        raise ValueError(f"{out} is not empty: stage into a new folder")
    exe = program(baseline)
    flags = FLAGS_V3 if V3_MARK in exe else FLAGS_BASELINE
    rt = {name: (PACKAGE / name).read_bytes() for name in COPIED}
    rt.update({name: (ROOT / source).read_bytes() for name, source in FROM_TREE.items()})
    if json.loads(rt["cognac-runtime.json"]) != {"format": 1, "runtime": "Cognac"}:
        raise ValueError('cognac-runtime.json must stay {"format": 1, "runtime": "Cognac"}')
    features = json.loads(rt["cognac-features.json"])
    if features.get("format") != 1 or not isinstance(features.get("features"), list):
        raise ValueError("cognac-features.json: format 1 with a features list")
    json.loads(rt["cognac-settings.json"])
    rt["bin/Cognac.exe"] = exe
    shaders = shader_files()
    for name, data in shaders.items():
        rt["bin/shader-replace/" + name] = data
    # As the stable package: the flat set, by name, for the launcher's check of the replacements.
    rt["tools/cognac-shaders.json"] = (json.dumps({n: digest(d) for n, d in sorted(shaders.items()) if "/" not in n},
                                                  indent=2) + "\n").encode()
    rt["BUILD.txt"] = (
        f"Cognac Next - experimental build of {BASE} ({BASE_COMMIT[:7]})\n"
        f"Cognac.exe SHA-256: {digest(exe).upper()}\n"
        f"Build: {build_id(exe)}\n"
        f"Compiled for: {flags} (build-next.ps1).\n"
        f"A modified build of {BASE} by skuza and contributors ({UPSTREAM}, commit {BASE_COMMIT}).\n"
        "GPL-3.0-or-later. What was changed and whose work this is: UPSTREAM-VODKA.md. Source: SOURCE.md.\n"
    ).encode()
    rt["SOURCE.md"] = (
        "# Source of this package\n\n"
        f"`bin\\Cognac.exe` and `bin\\shader-replace\\` are built from `runtime-next/` of the Cognac repository\n"
        "(https://github.com/tsyeyeywy-jpg/CognacEngine, branch `perf/cognac-3060-2k-optimization`): the source of\n"
        f"{BASE} ({UPSTREAM}, tag `v0.7.4`, commit `{BASE_COMMIT}`) with the changes\n"
        "`UPSTREAM-VODKA.md` lists. The first commit of `runtime-next/` there holds VODKA's files byte for byte, the\n"
        "following ones the changes, so `git log -- runtime-next` and `git diff` show exactly what differs.\n\n"
        "Licence: GPL-3.0-or-later (`LICENSE`); the notices of the parts compiled in are in `licenses\\`. Whoever\n"
        "passes this package on must pass the source on with it, or say where it is, as section 6 of the licence asks.\n\n"
        "Build (Rust 1.98.1 as `rust-toolchain.toml` pins it, Visual Studio Build Tools, Windows SDK 10.0.26100), in\n"
        "`runtime-next\\`:\n\n"
        "```powershell\n"
        "powershell -NoProfile -ExecutionPolicy Bypass -File build-next.ps1\n"
        "python -I -X utf8 package-next.py --out <new folder>\n"
        "```\n\n"
        "`build-next.ps1` runs `cargo build --locked --release -p larp --bin Cognac` with the compiler flags of VODKA's\n"
        "own published builds (its `scripts/build-release.ps1`): `-C target-cpu=x86-64-v3`,\n"
        "`CARGO_PROFILE_RELEASE_LTO=fat`, `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`, and two `--remap-path-prefix` flags\n"
        "that keep the folder of the builder's user out of the program. An x86-64-v3 program needs a CPU with AVX2\n"
        "and does not check for it itself.\n\n"
        f"This package's program was compiled for: {flags}.\n"
    ).encode()
    # (The program was looked at in `program`; a script or a text may name such a folder as an example.)
    for name, data in rt.items():
        found = local_paths(name, data)
        if found:
            print(f"note: {name} names a path of the builder's profile: {', '.join(found[:3])}", file=sys.stderr)
    for name, data in sorted(rt.items()):
        path = out / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    (out / "SHA256SUMS.txt").write_bytes(checksums(rt))
    size = sum(len(data) for data in rt.values())
    print(f"staged {len(rt) + 1} files, {size} bytes, into {out}")
    print(f"bin/Cognac.exe {len(exe)} bytes, SHA-256 {digest(exe).upper()}, build {build_id(exe)}")
    print(f"bin/shader-replace: {len(shaders)} files ({sum(1 for n in shaders if n.endswith('.dxil'))} compiled)")
    return check(out)


def check(folder: Path) -> int:
    sums = {}
    for line in (folder / "SHA256SUMS.txt").read_text(encoding="utf-8").splitlines():
        found = re.fullmatch(r"([0-9a-f]{64})  (\S.*)", line)
        if not found:
            raise ValueError(f"SHA256SUMS.txt: not a checksum line: {line}")
        sums[found.group(2)] = found.group(1)
    here = {path.relative_to(folder).as_posix() for path in folder.rglob("*") if path.is_file()} - {"SHA256SUMS.txt"}
    wrong = sorted(name for name in sums if name not in here or digest((folder / name).read_bytes()) != sums[name])
    extra = sorted(here - set(sums))
    vendor = sorted(name for name in here if re.search(r"(?i)(nvngx|sl\.|amd_fidelityfx|libxe|d3d12core|sdl3)[^/]*\.dll$", name))
    print(f"check: {len(sums)} files listed; differing or missing: {wrong or 'none'}; not listed: {extra or 'none'}; "
          f"vendor libraries: {vendor or 'none'}")
    return 1 if wrong or extra or vendor else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--presets", type=Path)
    parser.add_argument("--check", type=Path)
    parser.add_argument("--baseline", action="store_true",
                        help="with --out: take a program that is not an x86-64-v3 build")
    args = parser.parse_args()
    if args.presets:
        return write_presets(args.presets)
    if args.check:
        return check(args.check)
    if args.out:
        return stage(args.out, args.baseline)
    parser.error("one of --out, --presets, --check")
    return 2


if __name__ == "__main__":
    sys.exit(main())
