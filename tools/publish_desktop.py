"""Sign and atomically stage Desktop-only updates locally, independently of the City release publisher."""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import time
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_sign

PIN = release_sign.BACKEND / "desktop_publisher.json"
KEY_DIR = release_sign.default_dir() / "desktop"
KEY = KEY_DIR / release_sign.KEY_NAME


def init():
    if not KEY.is_file():
        if PIN.exists():
            raise SystemExit("A publisher is already pinned. Restore the matching private key before publishing.")
        release_sign.cmd_keygen(argparse.Namespace(dir=KEY_DIR))
    u = release_sign.backend()
    public = release_sign.entry(u, release_sign.read_seed(str(KEY)))
    if PIN.exists():
        if json.loads(PIN.read_text(encoding="utf8")) != public:
            raise SystemExit("Signing key mismatch")
        return
    with PIN.open("x", encoding="utf8") as out:
        json.dump(public, out)
        out.write("\n")


def publish(file: Path):
    u = release_sign.backend()
    worker = u._worker_module()
    version = u.common.VERSION
    if file.name != f"Cognac-{version}-win64-portable.zip":
        raise SystemExit("Publish the launcher-only archive of the current version.")
    seed = release_sign.read_seed(str(KEY))
    if json.loads(PIN.read_text(encoding="utf8")) != release_sign.entry(u, seed):
        raise SystemExit("The current signing key does not belong to this project.")
    digest = worker.digest(file)
    entries = worker.inspect_release(file, digest, version)
    with zipfile.ZipFile(file) as archive:
        paths = {name for _, name, _ in entries}
        if not u.DESKTOP_FILES <= paths:
            raise SystemExit("Incomplete desktop archive")
        if archive.read("Cognac/launcher/cognac/backend/desktop_publisher.json") != PIN.read_bytes():
            raise SystemExit("The packaged publisher pin differs from the project")
        if any(item.filename.startswith("Cognac/runtime/bin/") for item in archive.infolist()):
            raise SystemExit("Refusing to publish game or runtime files")
        for info, name, expected in entries:
            if expected and hashlib.sha256(archive.read(info)).hexdigest() != expected:
                raise SystemExit("Invalid package checksum: " + name)
    index = u.desktop_index()
    index.parent.mkdir(parents=True, exist_ok=True)
    if index.exists():
        prior = u.desktop_release(include_current=True)
        if prior and u.compare_versions(prior["launcher"]["version"], version) >= 0:
            if prior["launcher"]["asset"]["sha256"] == digest:
                print("Already published")
                return
            raise SystemExit("Increase the launcher version before publishing another build.")
    data = {"product":"Cognac Desktop", "format":1, "version":version, "size":file.stat().st_size,
            "sha256":digest, "released":time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}
    payload = json.dumps(data, sort_keys=True, separators=(",", ":")).encode("ascii")
    envelope = {"payload":base64.b64encode(payload).decode("ascii"), "signature":u.signature_line(seed, payload)}
    with tempfile.TemporaryDirectory(dir=index.parent) as tmp:
        staged = Path(tmp) / file.name
        shutil.copyfile(file, staged)
        if worker.digest(staged) != digest:
            raise SystemExit("Staging failed")
        check = Path(tmp) / "desktop-release.json"
        check.write_text(json.dumps(envelope), encoding="ascii")
        os.replace(staged, index.parent / file.name)
        os.replace(check, index)
    if u.desktop_release(include_current=True)["launcher"]["asset"]["sha256"] != digest:
        raise SystemExit("Post-publish verification failed")
    print(f"Desktop {version} signed and staged at {index.parent}")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    group = cli.add_mutually_exclusive_group(required=True)
    group.add_argument("--init", action="store_true")
    group.add_argument("--archive", type=Path)
    args = cli.parse_args()
    if args.init:
        init()
    else:
        publish(args.archive)

