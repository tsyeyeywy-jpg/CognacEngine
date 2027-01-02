"""Checks a release and packs it.

  python scripts/release.py --check
      The version is the same in every place that states one, and every document is there.
  python scripts/release.py --pack BUILD AGILITY OUT
      The same, then the portable ZIP with its checksum in OUT (a folder without one).
      BUILD holds the release builds (launcher, native, third_party and translator, each a cargo
      target folder), AGILITY is Microsoft.Direct3D.D3D12 1.620.2 as NuGet gives it.

The version is the launcher's (launcher/Cargo.toml). Everything else has to agree with it.
"""

import hashlib
import io
import os
from pathlib import Path
import re
import sys
import zipfile

ROOT = Path(__file__).resolve().parents[1]
REPOSITORY = "https://github.com/tsyeyeywy-jpg/CognacEngine"
AGILITY = "70489669c2bbeaf318b62d72b0ac3e753d521387bfc848c9763791c4e920bfcc"
# What the ZIP has to hold: served under the first name, from the second.
DOCUMENTS = {
    "CREDITS.md": "CREDITS.md",
    "GATE_REPORT.md": "docs/ACTIVITY_GATE_V4_{version}.md",
    "LICENSE": "LICENSE",
    "README.md": "docs/Quickstart.md",
    "THIRD-PARTY-NOTICES.md": "THIRD-PARTY-NOTICES.md",
}
# The projects the release is built on, by what their row in CREDITS.md links to.
UPSTREAM = ("github.com/recompdev/tequila", "gitlab.com/j-group9013850/J-BOX", "larpcity/larp", "skuza/vodka", "larp-more-better/larp-more-better")


def text(path):
    return (ROOT / path).read_text(encoding="utf-8-sig")


def found(path, pattern):
    hit = re.search(pattern, text(path), re.MULTILINE)
    return hit[1] if hit else None


def check():
    version = found("launcher/Cargo.toml", r'^version = "([^"]+)"')
    numbers = version.replace(".", ",") + ",0"
    stated = {
        "launcher/Cargo.lock": found("launcher/Cargo.lock", r'name = "congac-launcher"\r?\nversion = "([^"]+)"'),
        "launcher/congac-launcher.rc": found("launcher/congac-launcher.rc", r'"ProductVersion", "([^"]+)"'),
        "launcher/congac-launcher.rc (file)": found("launcher/congac-launcher.rc", r'"FileVersion", "([^"]+)"'),
        "native/crates/tequila-overlay/Cargo.toml": found("native/crates/tequila-overlay/Cargo.toml", r'^version = "([^"]+)"'),
        "native/Cargo.lock": found("native/Cargo.lock", r'name = "tequila-overlay"\r?\nversion = "([^"]+)"'),
        "README.md": found("README.md", r"<h1[^>]*>Congac ([\d.]+)</h1>"),
        "README.md (news)": found("README.md", r"^## New in ([\d.]+)"),
        "docs/Quickstart.md": found("docs/Quickstart.md", r"^# Congac ([\d.]+)"),
        "CREDITS.md": found("CREDITS.md", r"CongacEngine ([\d.]+) is"),
        "THIRD-PARTY-NOTICES.md": found("THIRD-PARTY-NOTICES.md", r"^Congac ([\d.]+) is"),
    }
    errors = [f"{place} says {said}, not {version}" for place, said in stated.items() if said != version]
    resource = text("launcher/congac-launcher.rc")
    errors += [f"launcher/congac-launcher.rc: {name} is not {numbers}" for name in ("FILEVERSION", "PRODUCTVERSION") if f"{name} {numbers}" not in resource]
    for place in ("THIRD-PARTY-NOTICES.md", "CREDITS.md", "docs/Quickstart.md"):
        errors += [f"{place} links to {tag}" for tag in set(re.findall(r"CognacEngine/(?:tree|blob)/(v[\d.]+)", text(place))) if tag != f"v{version}"]
    if f"{REPOSITORY}/tree/v{version}" not in text("THIRD-PARTY-NOTICES.md"):
        errors.append("THIRD-PARTY-NOTICES.md does not link to the source of this version")
    for name, source in DOCUMENTS.items():
        path = ROOT / source.format(version=version)
        if not path.is_file() or not path.stat().st_size:
            errors.append(f"{name}: no {source.format(version=version)}")
    errors += [f"CREDITS.md does not name {project}" for project in UPSTREAM if project not in text("CREDITS.md")]
    if not any((ROOT / "docs/licenses").rglob("*")):
        errors.append("docs/licenses is empty")
    return version, errors


def pack(version, build, agility, out):
    files = {
        "congac-launcher.exe": build / "launcher/release/congac-launcher.exe",
        "congac.exe": build / "translator/release/congac.exe",
        "bin/congac_controls.dll": build / "third_party/release/congac_controls.dll",
        "congac.ico": ROOT / "launcher/assets/congac.ico",
        "native/antilag-LICENSE.txt": ROOT / "native/crates/tequila-pc/src/render/antilag-LICENSE.txt",
    }
    files |= {f"native/{name}": build / "native/release" / name for name in ("congac_native.dll", "congac-native-make.exe", "congac-pack.exe")}
    files |= {name: ROOT / source.format(version=version) for name, source in DOCUMENTS.items()}
    files |= {path.relative_to(ROOT).as_posix(): path for path in (ROOT / "docs/licenses").rglob("*") if path.is_file()}
    replaced = re.compile(r"[a-f0-9]{16}\.[a-z0-9_-]+\.(dxil|views|interface|cbvs|srvs|tsrvs|tuavs)")
    files |= {f"shader-replace/{path.name}": path for path in (ROOT / "translator/target/shader-replace").iterdir() if replaced.fullmatch(path.name)}
    data = {name: path.read_bytes() for name, path in files.items()}
    # Links that lead out of the ZIP lead to this version's source instead.
    for name, base in (("GATE_REPORT.md", "docs/"), ("CREDITS.md", ""), ("THIRD-PARTY-NOTICES.md", "")):
        def link(hit):
            target = os.path.normpath(base + hit[1].decode()).replace("\\", "/")
            return hit[0] if target in data else f"]({REPOSITORY}/blob/v{version}/{target}".encode()
        data[name] = re.sub(rb"\]\((?!https?://|#)([^)#]+)", link, data[name])
    package = agility.read_bytes()
    if hashlib.sha256(package).hexdigest() != AGILITY:
        raise SystemExit("error: that is not Microsoft.Direct3D.D3D12 1.620.2")
    with zipfile.ZipFile(io.BytesIO(package)) as nuget:
        names = set(nuget.namelist())
        part = lambda name: nuget.read(name if name in names else name.replace(" ", "%20"))
        core = part("build/native/bin/x64/D3D12Core.dll")
        data |= {"D3D12/D3D12Core.dll": core, "native/D3D12/D3D12Core.dll": core, "native/D3D12/LICENSE.txt": part("LICENSE.txt")}
        data |= {f"docs/licenses/Direct3D/{name}": part(name) for name in ("LICENSE.txt", "LICENSE-CODE.txt", "distributable files.txt")}

    errors = [f"{name} is empty" for name, content in data.items() if not content]
    for name, content in data.items():
        errors += [f"{name} holds the path {path.decode(errors='replace')}" for path in set(re.findall(rb'(?i)[a-z]:[\\/]users[\\/][^\\/\0"]{1,30}', content))]
    for name in ("congac-launcher.exe", "congac.exe"):
        if version.encode() not in data[name] and version.encode("utf-16-le") not in data[name]:
            errors.append(f"{name} was not built as {version}")
    allowed = (".dll", ".exe", ".md", ".txt", ".ico", ".html", ".dxil", ".views", ".interface", ".cbvs", ".srvs", ".tsrvs", ".tuavs")
    errors += [f"{name} does not belong in a release" for name in data if not name.endswith(allowed) and not name.startswith("docs/licenses/") and name != "LICENSE"]
    target = out / f"Congac-{version}-win64-portable.zip"
    if target.exists():
        errors.append(f"{target} is there already")
    if errors:
        return errors
    out.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as made:
        for name in sorted(data):
            made.writestr(name, data[name])
    with zipfile.ZipFile(target) as made:
        if made.testzip() or any(hashlib.sha256(made.read(name)).digest() != hashlib.sha256(content).digest() for name, content in data.items()):
            return [f"{target} does not read back as it was written"]
    digest = hashlib.sha256(target.read_bytes()).hexdigest()
    (out / "SHA256SUMS.txt").write_text(f"{digest}  {target.name}\n", newline="\n")
    print(f"{target.name}: {len(data)} files, {target.stat().st_size} bytes, SHA-256 {digest}")
    return []


def main():
    arguments = sys.argv[1:]
    if arguments != ["--check"] and not (len(arguments) == 4 and arguments[0] == "--pack"):
        raise SystemExit(__doc__)
    version, errors = check()
    if not errors and arguments[0] == "--pack":
        errors = pack(version, *map(Path, arguments[1:]))
    for error in errors:
        print("error:", error)
    if not errors:
        print(f"{version}: every place agrees, every document is there")
    return bool(errors)


if __name__ == "__main__":
    sys.exit(main())
