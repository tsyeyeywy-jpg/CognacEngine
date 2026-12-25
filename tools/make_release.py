#!/usr/bin/env python3
"""The update manifest and checksums of a Cognac release, from its archives.

    python -I tools/make_release.py --tag v1.4.0 --launcher dist/Cognac-1.4.0-win64-portable.zip
        [--runtime dist/Cognac-runtime-1.4.0.0-win64.zip]
        [--bundle dist/Cognac-1.4.0-with-runtime-1.4.0.0-win64.zip]
        [--bridge dist/VictoriaEngine-1.4.0-win64-portable.zip]
        [--channel stable|experimental] [--changes-en FILE] [--changes-ru FILE] [--min-launcher-update 1.3.0]
        [--runtime-min-launcher 1.4.0] [--pipeline-format N] [--reset-pipelines] [--translator TEXT]
        [--out DIR] [--sign [--key FILE]]

Writes into --out (default: the launcher archive's folder) update-manifest.json, SHA256SUMS.txt of every asset and
the manifest, and with --sign update-manifest.sig (tools/release_sign.py). The archives are opened and checked
first: names and versions (the launcher's VERSION line, the runtime's BUILD.txt), the SHA256SUMS.txt inside each,
the runtime as the launcher's own inspection sees it (updates.inspect_runtime_archive), and that no archive holds a
user's file, a local profile path, a key or a game file. The manifest is validated with the launcher's own rules.

Launcher 1.3.0 compatibility: its own check looks for VictoriaEngine-X.Y.Z-win64-portable.zip in the latest release
that is not a pre-release and whose tag is vX.Y.Z. tools/build_release.py --bridge writes that archive from the same
package; given here with --bridge it is checked like the others and listed in SHA256SUMS.txt. The signed manifest
does not name it: the launchers that read the manifest never install it.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import time
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_sign  # noqa: E402

REPO = Path(__file__).resolve().parents[1]
FORBIDDEN_NAMES = re.compile(r"(?i)(^|/)(user\.env|user\.ps1|game-dir\.txt|update-signing-key\.txt|[^/]*\.pem|"
                             r"[^/]*\.key|game_scarlett_master\.exe|[^/]*\.dmp)$")
FORBIDDEN_DIRS = re.compile(r"(?i)(^|/)(data|cache|logs|saves|profiles|screenshots)/")
LOCAL_PATH = re.compile(rb"(?i)[a-z]:[\\/]users[\\/][^\\/\x00]{1,64}[\\/]")


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def audit(path: Path, prefix: str, allow_dirs=()) -> list[str]:
    """Problems of an archive's contents: a user's file, a key, a game file, a local profile path."""
    problems = []
    with zipfile.ZipFile(path) as z:
        for info in z.infolist():
            name = info.filename
            if not name.startswith(prefix):
                problems.append(f"{path.name}: {name} is outside {prefix}")
                continue
            rel = name[len(prefix):]
            if FORBIDDEN_NAMES.search(rel):
                problems.append(f"{path.name}: {rel} must not be published")
            if FORBIDDEN_DIRS.search(rel) and not any(rel.startswith(d) for d in allow_dirs):
                problems.append(f"{path.name}: {rel} is in a user folder")
            if info.is_dir() or info.file_size > 64 << 20:
                continue
            if rel.endswith((".py", ".ps1", ".cmd", ".bat", ".json", ".txt", ".md", ".ini", ".js", ".html", ".css")):
                content = z.read(info)
                if rel == "python/Lib/ntpath.py":
                    # CPython's splitroot documentation contains a fictional path.
                    content = content.replace(b"splitroot('C:/Users/Barney') == ('C:', '/', 'Users/Barney')", b"")
                if LOCAL_PATH.search(content):
                    problems.append(f"{path.name}: {rel} holds a local profile path")
    return problems


def launcher_version(path: Path) -> str:
    match = re.fullmatch(r"Cognac-(\d+\.\d+\.\d+)-win64-portable\.zip", path.name)
    if not match:
        raise SystemExit(f"{path.name}: expected Cognac-X.Y.Z-win64-portable.zip")
    with zipfile.ZipFile(path) as z:
        common = z.read("Cognac/launcher/cognac/backend/common.py").decode("utf-8")
        keys = json.loads(z.read("Cognac/launcher/cognac/backend/update_keys.json").decode("utf-8"))
    if f'VERSION = "{match.group(1)}"' not in common.splitlines():
        raise SystemExit(f"{path.name}: its common.py is not version {match.group(1)}")
    if not keys.get("keys"):
        print(f"warning: {path.name} carries no update signing key: it cannot verify any later update",
              file=sys.stderr)
    return match.group(1)


def runtime_identity(u, path: Path) -> tuple[str, str]:
    match = re.fullmatch(r"Cognac-runtime-(\d+\.\d+\.\d+\.\d+)-win64\.zip", path.name)
    if not match:
        raise SystemExit(f"{path.name}: expected Cognac-runtime-A.B.C.D-win64.zip")
    entries = u.inspect_runtime_archive(path, match.group(1))
    exe = entries["bin/Cognac.exe"][1]
    if not exe:
        raise SystemExit(f"{path.name}: bin/Cognac.exe is not in its SHA256SUMS.txt")
    return match.group(1), exe


def asset(tag: str, path: Path) -> dict:
    return {"name": path.name, "url": f"https://github.com/{release_sign.backend().REPO}/releases/download/{tag}/"
                                     f"{path.name}", "size": path.stat().st_size, "sha256": sha256(path)}


def bridge_identity(path: Path) -> str:
    """The version of a bridge archive (tools/build_release.py --bridge), checked against launcher 1.3.0's rules."""
    match = re.fullmatch(r"VictoriaEngine-(\d+\.\d+\.\d+)-win64-portable\.zip", path.name)
    if not match:
        raise SystemExit(f"{path.name}: expected VictoriaEngine-X.Y.Z-win64-portable.zip")
    with zipfile.ZipFile(path) as z:
        names = set(z.namelist())
        common = z.read("VictoriaEngine/launcher/victora/backend/common.py").decode("utf-8")
        listed = dict(reversed(line.split("  ", 1)) for line in
                      z.read("VictoriaEngine/SHA256SUMS.txt").decode("utf-8").splitlines() if line.strip())
        wrong = [name for name, digest in listed.items()
                 if f"VictoriaEngine/{name}" not in names or
                 hashlib.sha256(z.read(f"VictoriaEngine/{name}")).hexdigest() != digest]
    if f'VERSION = "{match.group(1)}"' not in common.splitlines():
        raise SystemExit(f"{path.name}: it does not name version {match.group(1)} where launcher 1.3.0 reads it")
    if wrong or len(listed) != len(names) - 1:
        raise SystemExit(f"{path.name}: its SHA256SUMS.txt does not match its files: {', '.join(wrong[:5])}")
    return match.group(1)


def lines(path: str | None) -> list[str]:
    if not path:
        return []
    return [line.strip().lstrip("-* ").strip() for line in Path(path).read_text(encoding="utf-8").splitlines()
            if line.strip() and not line.lstrip().startswith("#")]


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--launcher", type=Path)
    ap.add_argument("--runtime", type=Path)
    ap.add_argument("--bundle", type=Path)
    ap.add_argument("--bridge", type=Path, help="the archive launcher 1.3.0 updates itself from")
    ap.add_argument("--channel", choices=("stable", "experimental", "beta", "nightly"), default="stable")
    ap.add_argument("--changes-en")
    ap.add_argument("--changes-ru")
    ap.add_argument("--min-launcher-update", default="1.3.0")
    ap.add_argument("--runtime-min-launcher", default="1.4.0")
    ap.add_argument("--known-build", action="append", default=[], metavar="VERSION=SHA256",
                    help="an earlier published runtime executable (so it counts as official)")
    ap.add_argument("--pipeline-format", type=int)
    ap.add_argument("--reset-pipelines", action="store_true")
    ap.add_argument("--translator", default="")
    ap.add_argument("--out", type=Path)
    ap.add_argument("--sign", action="store_true")
    ap.add_argument("--key")
    args = ap.parse_args(argv)
    u = release_sign.backend()
    if not args.launcher and not args.runtime:
        raise SystemExit("give --launcher, --runtime or both")
    out = args.out or (args.launcher or args.runtime).parent
    out.mkdir(parents=True, exist_ok=True)

    problems = []
    data = {"format": 1, "product": "Cognac", "channel": args.channel, "tag": args.tag,
            "released": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "notes_url": f"https://github.com/{u.REPO}/releases/tag/{args.tag}",
            "changes": {"en": lines(args.changes_en), "ru": lines(args.changes_ru)},
            "caches": {"pipeline_format": args.pipeline_format, "reset_pipelines": args.reset_pipelines,
                       "translator": args.translator}}
    assets = []
    if args.launcher:
        version = launcher_version(args.launcher)
        if args.channel == "stable" and args.tag != f"v{version}":
            raise SystemExit(f"a stable release's tag is v{version} (launcher 1.3.0 reads it): not {args.tag}")
        problems += audit(args.launcher, "Cognac/", allow_dirs=("runtime/README.txt",))
        data["launcher"] = {"version": version, "min_version_for_update": args.min_launcher_update,
                            "asset": asset(args.tag, args.launcher)}
        with zipfile.ZipFile(args.launcher) as archive:
            if "Cognac/launcher/desktop/CognacUI.exe" in archive.namelist():
                data["launcher"]["desktop"] = True
        assets.append(args.launcher)
    if args.runtime:
        version, exe = runtime_identity(u, args.runtime)
        problems += audit(args.runtime, "runtime/")
        known = dict(item.split("=", 1) for item in args.known_build)
        known.update(u.KNOWN_RUNTIME_BUILDS)
        data["runtime"] = {"version": version, "min_launcher": args.runtime_min_launcher, "exe_sha256": exe,
                           "known_builds": {k: v for k, v in known.items() if k != version},
                           "asset": asset(args.tag, args.runtime)}
        assets.append(args.runtime)
    if args.bundle:
        problems += audit(args.bundle, "Cognac/", allow_dirs=("runtime/",))
        data["bundle"] = asset(args.tag, args.bundle)
        assets.append(args.bundle)
    if args.bridge:
        if not args.launcher or bridge_identity(args.bridge) != data["launcher"]["version"]:
            raise SystemExit("the bridge must come with the launcher archive of the same version")
        if args.channel != "stable":
            raise SystemExit("launcher 1.3.0 never sees a pre-release: a bridge belongs to a stable release")
        problems += audit(args.bridge, "VictoriaEngine/")
        assets.append(args.bridge)
    if problems:
        print("\n".join(problems), file=sys.stderr)
        raise SystemExit("refused: the archives hold files that must not be published")

    u.validate_manifest(data)
    manifest = out / u.MANIFEST_NAME
    manifest.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    listed = assets + [manifest]
    if args.sign:
        code = release_sign.main(["sign", str(manifest)] + (["--key", args.key] if args.key else []))
        if code != 0:
            raise SystemExit("the signing key is not one the launchers trust")
        listed.append(out / u.SIGNATURE_NAME)
    (out / "SHA256SUMS.txt").write_text("".join(f"{sha256(p)}  {p.name}\n" for p in listed), encoding="ascii")
    print(f"{manifest}\n" + "\n".join(f"  {p.name}  {p.stat().st_size} bytes  {sha256(p)}" for p in listed))
    return 0


if __name__ == "__main__":
    sys.exit(main())
