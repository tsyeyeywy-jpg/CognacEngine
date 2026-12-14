#!/usr/bin/env python3
"""The Ed25519 key that signs Cognac's update manifests (launcher/cognac/backend/updates.py).

    python -I tools/release_sign.py keygen [--dir DIR]            a new key, kept outside the repository
    python -I tools/release_sign.py public [--key FILE]           the entry for launcher/cognac/backend/update_keys.json
    python -I tools/release_sign.py sign MANIFEST [--key FILE]    writes update-manifest.sig beside MANIFEST
    python -I tools/release_sign.py verify MANIFEST [SIG] [--keys update_keys.json]

The private key is 32 random bytes in hex, in DIR\\update-signing-key.txt (default %USERPROFILE%\\.cognac).
It never goes into the repository, a release or a user's build: keygen refuses a folder inside this repository, and
sign reads the key from --key, or from the environment variable COGNAC_UPDATE_SIGNING_KEY (GitHub Actions: a
repository secret). Only the public key is published, in update_keys.json. Standard library only.
"""
from __future__ import annotations

import argparse
import importlib.util
import json
import os
import secrets
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
BACKEND = REPO / "launcher" / "cognac" / "backend"
KEY_NAME = "update-signing-key.txt"
ENV_KEY = "COGNAC_UPDATE_SIGNING_KEY"


def _load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def backend():
    """updates.py (with its ed25519.py), loaded from the repository."""
    if "cognac_common" not in sys.modules:
        _load("cognac_common", BACKEND / "common.py")
    return _load("cognac_updates_release", BACKEND / "updates.py")


def default_dir() -> Path:
    return Path(os.environ.get("USERPROFILE") or Path.home()) / ".cognac"


def read_seed(path: str | None) -> bytes:
    text = os.environ.get(ENV_KEY, "") if not path else Path(path).read_text(encoding="ascii")
    if not path and not text:
        path = str(default_dir() / KEY_NAME)
        text = Path(path).read_text(encoding="ascii")
    seed = bytes.fromhex(text.strip())
    if len(seed) != 32:
        raise SystemExit("the signing key must be 32 bytes in hex")
    return seed


def entry(u, seed: bytes) -> dict:
    public = u.ed25519.public_key(seed)
    return {"id": u.key_id(public), "public": public.hex()}


def cmd_keygen(args) -> int:
    folder = Path(args.dir or default_dir()).resolve()
    if folder == REPO or REPO in folder.parents:
        raise SystemExit(f"refused: {folder} is inside the repository; keep the private key outside it")
    folder.mkdir(parents=True, exist_ok=True)
    path = folder / KEY_NAME
    if path.exists():
        raise SystemExit(f"refused: {path} exists (a key is never overwritten)")
    seed = secrets.token_bytes(32)
    with open(path, "x", encoding="ascii") as out:
        out.write(seed.hex() + "\n")
    u = backend()
    print(f"private key: {path}  (back it up offline; anyone with it can sign updates)")
    print("add to launcher/cognac/backend/update_keys.json \"keys\":")
    print(json.dumps(entry(u, seed)))
    return 0


def cmd_public(args) -> int:
    print(json.dumps(entry(backend(), read_seed(args.key))))
    return 0


def cmd_sign(args) -> int:
    u = backend()
    manifest = Path(args.manifest)
    raw = manifest.read_bytes()
    u.validate_manifest(json.loads(raw.decode("utf-8")))
    seed = read_seed(args.key)
    line = u.signature_line(seed, raw)
    out = manifest.with_name(u.SIGNATURE_NAME)
    out.write_text(line, encoding="ascii")
    key = entry(u, seed)
    trusted = json.loads((BACKEND / "update_keys.json").read_text(encoding="utf-8")).get("keys", [])
    print(f"signed {manifest.name} with key {key['id']} -> {out}")
    if key["id"] not in {k.get("id") for k in trusted}:
        print("warning: this key is not in launcher/cognac/backend/update_keys.json: launchers will refuse it",
              file=sys.stderr)
        return 2
    return 0


def cmd_verify(args) -> int:
    u = backend()
    manifest = Path(args.manifest)
    sig = Path(args.signature) if args.signature else manifest.with_name(u.SIGNATURE_NAME)
    keys_file = Path(args.keys) if args.keys else BACKEND / "update_keys.json"
    keys = u.trusted_keys(type("Ctx", (), {"update_keys": json.loads(keys_file.read_text(encoding="utf-8"))["keys"]})())
    try:
        data = u.read_manifest(manifest.read_bytes(), sig.read_text(encoding="ascii"), keys)
    except u.UpdateError as err:
        raise SystemExit(f"NOT valid: {err}") from None
    print(f"valid: {data['tag']} launcher {data['launcher'] and data['launcher']['version']} "
          f"runtime {data['runtime'] and data['runtime']['version']}")
    return 0


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="command", required=True)
    p = sub.add_parser("keygen")
    p.add_argument("--dir")
    p.set_defaults(fn=cmd_keygen)
    p = sub.add_parser("public")
    p.add_argument("--key")
    p.set_defaults(fn=cmd_public)
    p = sub.add_parser("sign")
    p.add_argument("manifest")
    p.add_argument("--key")
    p.set_defaults(fn=cmd_sign)
    p = sub.add_parser("verify")
    p.add_argument("manifest")
    p.add_argument("signature", nargs="?")
    p.add_argument("--keys")
    p.set_defaults(fn=cmd_verify)
    args = ap.parse_args(argv)
    return args.fn(args)


if __name__ == "__main__":
    sys.exit(main())
