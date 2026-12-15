"""runtime-src/package-city.py: the package holds exactly what the sources make, whole and signed.

    python -I tests\\test_cognac_package_runtime.py

A made-up source tree in a temporary folder; no compiler, no game, no network.
"""
import importlib.util
import io
import json
import os
import re
import struct
import sys
import tempfile
import unittest
import zipfile
from contextlib import redirect_stdout
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("package_city", REPO / "runtime-src" / "package-city.py")
city = importlib.util.module_from_spec(spec)
sys.modules["package_city"] = city
spec.loader.exec_module(city)

PLAIN, HEAP, OD = "0123456789abcdef.pixel", "89abcdef01234567.compute", "191ecaed66eea3b1.compute"


def container(size=64, signed=True):
    """A DXIL container's header: magic, hash, version, the size it states."""
    return (b"DXBC" + (b"\x5a" * 16 if signed else bytes(16)) + b"\x01\x00\x00\x00" + struct.pack("<I", size)).ljust(size, b"\1")


def put(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    return path


def program(version=None):
    version = version or city.RUNTIME_VERSION
    return b"MZ" + bytes(62) + version.encode("utf-16-le") + f" cognac-runtime-v{version} ".encode()


def tree(root):
    """A runtime source tree with three programs and what a build makes of them."""
    layout = b'#include "view_heap_layout.hlsli"\n'
    put(root / f"shaders/replace/{PLAIN}.hlsl", b"// #include view_heap_layout.hlsli is only named here\n")
    put(root / f"shaders/replace/{HEAP}.hlsl", layout)
    put(root / f"shaders/replace/{HEAP}.views", b"views 1\n")
    put(root / f"shaders/replace/{HEAP}.interface", b"interface 1\n")
    put(root / f"shaders/replace/{OD}.hlsl", layout)
    put(root / "shaders/replace/view_heap_layout.hlsli", b"")
    put(root / "shaders/replace/README.md", b"#\n")
    for name in (f"{PLAIN}.dxil", f"{HEAP}.dxil", f"heap-2097152/{HEAP}.dxil", f"{OD}.dxil", f"heap-2097152/{OD}.dxil",
                 f"nvidia-od/{OD}.dxil", f"nvidia-od/heap-2097152/{OD}.dxil"):
        put(root / "target/shader-replace" / name, container())
    put(root / f"target/shader-replace/{HEAP}.views", b"views 1\n")
    put(root / f"target/shader-replace/{HEAP}.interface", b"interface 1\n")
    for name in city.PACKAGE:
        put(root / "package" / name, b'{"format": 1}' if name.endswith(".json") else b"text\r\n")
    put(root / "target/release/Cognac.exe", program())
    put(root / "LICENSE", b"GPL-3.0\n")
    return root


class PackageRuntime(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.root = tree(Path(self.folder.name) / "runtime-src")
        self.out = self.root / "target/shader-replace"

    def tearDown(self):
        self.folder.cleanup()

    def refused(self, text):
        with self.assertRaisesRegex(ValueError, text):
            city.runtime_files(self.root, "1.5.0")

    def test_the_set_is_worked_out_from_the_sources(self):
        rt = city.runtime_files(self.root, "1.5.0")
        shaders = {n.removeprefix("bin/shader-replace/") for n in rt if n.startswith("bin/shader-replace/")}
        self.assertEqual(shaders, {
            f"{PLAIN}.dxil", f"{HEAP}.dxil", f"heap-2097152/{HEAP}.dxil", f"{HEAP}.views", f"{HEAP}.interface", f"{OD}.dxil",
            f"heap-2097152/{OD}.dxil", f"nvidia-od/{OD}.dxil", f"nvidia-od/heap-2097152/{OD}.dxil"})
        self.assertEqual(set(json.loads(rt["tools/cognac-shaders.json"])), {n for n in shaders if "/" not in n})
        self.assertIn(city.RUNTIME_VERSION, rt["BUILD.txt"].decode())

    def test_the_licences_of_what_is_compiled_in_go_along(self):
        self.assertIn("THIRD-PARTY-LICENSES.txt", city.runtime_files(self.root, "1.5.0"))
        text = (REPO / "runtime-src/package/THIRD-PARTY-LICENSES.txt").read_text(encoding="utf-8")
        lock = (REPO / "runtime-src/Cargo.lock").read_text(encoding="utf-8")
        locked = set(re.findall(r'name = "([^"]+)"\r?\nversion = "([^"]+)"', lock))
        named = set(re.findall(r"(?m)^  ([a-z0-9_-]+) (\d+\.\S+)  \(", text))
        self.assertGreater(len(named), 50)
        self.assertEqual(named - locked, set(), "another version is built now: run runtime-src/third-party-licenses.py")
        for part in ("fast-bcpack 0.2.0", "libdeflate 1.27", "D3D12 Memory Allocator", "NVIDIA Image Scaling"):
            self.assertGreaterEqual(text.count(part), 2, f"{part}: named, and its terms")
        self.assertNotRegex(text, r"(?i)[a-z]:[\\/]users[\\/]")

    def test_a_missing_or_left_over_output_stops_the_package(self):
        (self.out / f"heap-2097152/{HEAP}.dxil").unlink()
        self.refused("missing, heap-2097152/")
        put(self.out / f"heap-2097152/{HEAP}.dxil", container())
        put(self.out / "ffffffffffffffff.mesh.dxil", container())
        self.refused("no source makes, ffffffffffffffff")

    def test_what_a_power_cut_leaves_is_never_shipped(self):
        path = self.out / f"{PLAIN}.dxil"
        path.write_bytes(bytes(64))
        self.refused("cut short or zeroed")
        path.write_bytes(container(128)[:100])
        self.refused("is cut short")
        path.write_bytes(b"")
        self.refused("cut short or zeroed")
        path.write_bytes(container())
        put(self.root / "package/tools/gpu_stats.py", bytes(512))
        self.refused("gpu_stats.py is empty or zeroed")

    def test_an_unsigned_container_is_refused(self):
        (self.out / f"{PLAIN}.dxil").write_bytes(container(signed=False))
        self.refused("not signed")

    def test_an_output_older_than_its_source_and_a_changed_copy_are_refused(self):
        source = self.root / f"shaders/replace/{PLAIN}.hlsl"
        made = (self.out / f"{PLAIN}.dxil").stat().st_mtime
        os.utime(source, (made + 60, made + 60))
        self.refused("is older than")
        os.utime(source, (made - 60, made - 60))
        (self.out / f"{HEAP}.views").write_bytes(b"views 2\n")
        self.refused("differs from its source")

    def test_a_source_that_names_no_program_is_refused(self):
        put(self.root / "shaders/replace/new.compute.hlsl", b"")
        self.refused("not named after a program")
        (self.root / "shaders/replace/new.compute.hlsl").unlink()
        put(self.root / "shaders/replace/aaaaaaaaaaaaaaaa.pixel.views", b"")
        self.refused("has no program")

    def test_the_program_must_be_this_version(self):
        exe = self.root / "target/release/Cognac.exe"
        exe.write_bytes(program("1.4.0.0"))
        self.refused("is not version")
        exe.write_bytes(b"MZ" + city.RUNTIME_VERSION.encode("utf-16-le"))
        self.refused("build-city.ps1")
        exe.write_bytes(bytes(64))
        self.refused("no Windows program")
        exe.write_bytes(program() + b"_Mtx_lock\0_Mtx_unlock\0")
        self.refused("a mutex it never makes")
        exe.write_bytes(program() + b"_Mtx_init_in_situ\0_Mtx_lock\0_Mtx_unlock\0")
        city.runtime_files(self.root, "1.5.0")

    def test_both_archives_list_every_file_with_its_hash(self):
        launcher = Path(self.folder.name) / "Cognac-1.5.0-win64-portable.zip"
        with zipfile.ZipFile(launcher, "w") as z:
            for name, data in {"CognacLauncher.exe": b"MZ", "runtime/README.txt": b"put one here", "SHA256SUMS.txt": b"old"}.items():
                z.writestr("Cognac/" + name, data)
        with zipfile.ZipFile(Path(self.folder.name) / "rt.zip", "w") as z:
            z.writestr("runtime/bin/SDL3.dll", b"dll")
            z.writestr("runtime/bin/SDL3-LICENSE.txt", b"zlib")
        saved = city.ROOT, city.SDL3_DLL_SHA256, city.SDL3_LICENSE_SHA256
        city.ROOT, city.SDL3_DLL_SHA256, city.SDL3_LICENSE_SHA256 = self.root, city.digest(b"dll"), city.digest(b"zlib")
        put(self.root.parent / "README.md", b"# Cognac\n")
        try:
            with redirect_stdout(io.StringIO()):
                city.main(launcher, Path(self.folder.name) / "rt.zip", city.digest(launcher.read_bytes()))
        finally:
            city.ROOT, city.SDL3_DLL_SHA256, city.SDL3_LICENSE_SHA256 = saved
        version = city.RUNTIME_VERSION
        for archive, top in ((f"Cognac-runtime-{version}-win64.zip", "runtime/"), (f"Cognac-1.5.0-with-runtime-{version}-win64.zip", "Cognac/")):
            with zipfile.ZipFile(Path(self.folder.name) / archive) as z:
                listed = dict(reversed(line.split("  ", 1)) for line in z.read(top + "SHA256SUMS.txt").decode().splitlines())
                names = {n.removeprefix(top) for n in z.namelist()} - {"SHA256SUMS.txt"}
                self.assertEqual(set(listed), names)
                for name, digest in listed.items():
                    self.assertEqual(city.digest(z.read(top + name)), digest, name)
            self.assertNotIn("runtime/README.txt", names)


class TheRealTree(unittest.TestCase):
    def test_every_file_of_the_package_is_there(self):
        missing = [n for n in city.PACKAGE if not (REPO / "runtime-src/package" / n).is_file()]
        self.assertEqual(missing, [])

    def test_the_rules_are_those_of_the_build_script(self):
        build = (REPO / "runtime-src/apps/larp/build.rs").read_text(encoding="utf-8")
        self.assertIn(f'name == "{city.NVIDIA_OD}"', build)
        self.assertEqual(set(re.findall(r'\.join\("((?:heap|nvidia)-[^"]+)"\)', build)), {"heap-2097152", "nvidia-od"})
        expected = city.expected_shaders(REPO / "runtime-src")
        sources = [p for p in (REPO / "runtime-src/shaders/replace").iterdir() if p.suffix in (".hlsl", ".views", ".interface")]
        self.assertEqual({p.stem + (".dxil" if p.suffix == ".hlsl" else p.suffix) for p in sources}, {n for n in expected if "/" not in n})

    def test_one_version_everywhere(self):
        script = (REPO / "runtime-src/build-city.ps1").read_text(encoding="utf-8")
        self.assertIn(f"$env:COGNAC_COMMIT = 'cognac-runtime-v{city.RUNTIME_VERSION}'", script)
        self.assertIn(f"$env:COGNAC_BUILD = 'v{city.RUNTIME_VERSION}-city'", script)


if __name__ == "__main__":
    unittest.main()
