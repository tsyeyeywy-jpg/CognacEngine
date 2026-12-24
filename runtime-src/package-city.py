"""Package a clean, locked City build. Never read a live installation.

    python package-city.py <Cognac-<launcher>-win64-portable.zip> <SDL3 zip | runtime zip> --launcher-sha256 HEX

The launcher archive is the one tools/build_release.py made for this release; its SHA-256 is pinned with
--launcher-sha256 (printed by build_release.py). SDL3.dll comes from the SDL3 release archive (pinned by its published
hash below) or from an earlier Cognac runtime archive; either way the DLL and its licence must be the exact
files pinned below, the ones every runtime since 1.3.1.5 ships.

What the build must have made is worked out from the sources, not counted: every program of shaders/replace in every
variant apps/larp/build.rs compiles, and nothing else. A file that is missing, left over from another build, older than
its source, cut short or zeroed (a power cut does that to a file written just before it) or unsigned stops the package.
"""
from hashlib import sha256
import json
from pathlib import Path
import re
import struct
import sys
import argparse
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parent
RUNTIME_VERSION = '1.5.0.0'
SOURCE = f'https://github.com/tsyeyeywy-jpg/CognacEngine/tree/runtime-v{RUNTIME_VERSION}/runtime-src'
SDL3_SHA256 = '368bed8b24e44ad9ea372990814f2343fcfb9e468abb7f8f4a3bc146c7304752'
SDL3_DLL_SHA256 = '66844f10251cc1c10619ed5d8e4e3224f564900ee6d69ba87d63de782addae40'
SDL3_LICENSE_SHA256 = '1c040b8271b37e5076359f8fd54240e371114112924d2df81ef87c7d6a1dfdfd'
PACKAGE = (
    'cognac-settings.json', 'cognac-runtime.json', 'cognac-features.json', 'Cognac.bat',
    'series-s-city-clear.cmd', 'configure.cmd', 'gpu-audit.cmd', 'bin/configure.ps1', 'bin/launch.ps1',
    'tools/gpu_stats.py',
    'tools/presets/settings-city-v2.ini', 'tools/presets/settings-city-clear.ini', 'tools/presets/settings-metro.ini',
    'tools/presets/settings-metro-plus.ini',
    'tools/presets/settings-series-x-performance.ini', 'tools/presets/settings-ps5-pro.ini',
    'THIRD-PARTY-LICENSES.txt',     # third-party-licenses.py writes it
)
# The folders of replacement programs and where apps/larp/build.rs puts each one's outputs, below target/shader-replace.
SHADER_SETS = (('shaders/replace', ''),)
# The program that also gets an unoptimised variant for NVIDIA's compiler (build.rs, `needs_nvidia_od`).
NVIDIA_OD = '191ecaed66eea3b1.compute'
PROGRAM = re.compile(r'[0-9a-f]{16}\.(?:compute|pixel|vertex|mesh)')


def digest(data):
    return sha256(data).hexdigest()


def verify(path, expected):
    if digest(path.read_bytes()) != expected:
        raise ValueError(f'Unexpected SHA-256 for {path.name}')


def sdl_files(path):
    """SDL3.dll and its licence: from SDL3's own archive (its hash pinned) or an earlier runtime archive."""
    with ZipFile(path) as z:
        names = set(z.namelist())
        if 'SDL3.dll' in names:
            verify(path, SDL3_SHA256)
            dll, licence = z.read('SDL3.dll'), z.read('LICENSE.txt')
        elif 'runtime/bin/SDL3.dll' in names:
            dll, licence = z.read('runtime/bin/SDL3.dll'), z.read('runtime/bin/SDL3-LICENSE.txt')
        else:
            raise ValueError(f'No SDL3.dll in {path.name}')
    if digest(dll) != SDL3_DLL_SHA256 or digest(licence) != SDL3_LICENSE_SHA256:
        raise ValueError(f'SDL3.dll or its licence in {path.name} is not the pinned file')
    return dll, licence


def expected_shaders(root, sets=SHADER_SETS):
    """{output below target/shader-replace: the source it is made from}, by the rules of apps/larp/build.rs."""
    expected = {}
    for folder, prefix in sets:
        sources = sorted((root / folder).iterdir())
        names = {path.name for path in sources}
        if not any(name.endswith('.hlsl') for name in names):
            raise ValueError(f'No replacement programs in {folder}')
        for path in sources:
            if path.suffix not in ('.hlsl', '.views', '.interface'):
                continue
            if not PROGRAM.fullmatch(path.stem):
                raise ValueError(f'{folder}/{path.name} is not named after a program')
            if path.suffix != '.hlsl':
                if path.stem + '.hlsl' not in names:
                    raise ValueError(f'{folder}/{path.name} has no program')
                expected[prefix + path.name] = path
                continue
            text = path.read_text(encoding='utf-8')
            layout = any(line.lstrip().startswith('#include') and 'view_heap_layout.hlsli' in line
                         for line in text.splitlines())
            places = [''] + ['heap-2097152/'] * layout
            if path.stem == NVIDIA_OD:
                places += ['nvidia-od/'] + ['nvidia-od/heap-2097152/'] * layout
            for place in places:
                expected[f'{prefix}{place}{path.stem}.dxil'] = path
    return expected


def check_container(name, data):
    """A DXIL container that Direct3D 12 takes: whole, of the size it states, and signed by the validator."""
    if len(data) < 32 or data[:4] != b'DXBC':
        raise ValueError(f'{name} is no compiled shader (cut short or zeroed?): delete it and build again')
    if struct.unpack_from('<I', data, 24)[0] != len(data):
        raise ValueError(f'{name} is cut short: delete it and build again')
    if not any(data[4:20]):
        raise ValueError(f'{name} is not signed: dxcompiler ran without its validator')


def read_shaders(root, sets=SHADER_SETS):
    """{output: bytes} of target/shader-replace, when it is exactly what the sources make."""
    folder = root / 'target/shader-replace'
    expected = expected_shaders(root, sets)
    found = {p.relative_to(folder).as_posix(): p for p in folder.rglob('*') if p.is_file()} if folder.is_dir() else {}
    missing, extra = sorted(expected.keys() - found.keys()), sorted(found.keys() - expected.keys())
    if missing:
        raise ValueError(f'{len(missing)} shader outputs are missing, {missing[0]} first: build again')
    if extra:
        raise ValueError(f'{len(extra)} shader outputs no source makes, {extra[0]} first: delete them')
    outputs = {}
    for name, path in sorted(found.items()):
        source, data = expected[name], path.read_bytes()
        if name.endswith('.dxil'):
            check_container(name, data)
            if path.stat().st_mtime < source.stat().st_mtime:
                raise ValueError(f'{name} is older than {source.name}: build again')
        elif data != source.read_bytes():
            raise ValueError(f'{name} differs from its source: build again')
        outputs[name] = data
    return outputs


def check_program(exe):
    """Cognac.exe is a Windows program of this very version (its resources and its log line say so)."""
    if exe[:2] != b'MZ':
        raise ValueError('target/release/Cognac.exe is no Windows program')
    if RUNTIME_VERSION.encode('utf-16-le') not in exe:
        raise ValueError(f'Cognac.exe is not version {RUNTIME_VERSION} (apps/larp/cognac.rc)')
    if f'cognac-runtime-v{RUNTIME_VERSION}'.encode() not in exe:
        raise ValueError(f'Cognac.exe was not built by build-city.ps1 for {RUNTIME_VERSION}')
    # crates/larp-gpu/build.rs, `_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR`: without it the program crashes at the start on
    # a PC whose Visual C++ runtime is older than 14.40. Its import table tells.
    if b'_Mtx_lock\0' in exe and b'_Mtx_init_in_situ\0' not in exe:
        raise ValueError('Cognac.exe locks a mutex it never makes: it would crash at the start with an older Visual C++ runtime')


def checksums(files):
    return ''.join(f'{digest(data)}  {name}\n' for name, data in sorted(files.items())).encode()


def archive(path, prefix, files):
    with ZipFile(path, 'w', ZIP_DEFLATED, compresslevel=7) as z:
        for name, data in sorted(files.items()):
            z.writestr(prefix + name, data)
        z.writestr(prefix + 'SHA256SUMS.txt', checksums(files))
    print(path.name, path.stat().st_size, digest(path.read_bytes()))


def runtime_files(root, launcher_version):
    """{name below runtime/: bytes} without SDL3."""
    rt = {}
    for name in PACKAGE:
        data = (root / 'package' / name).read_bytes()
        if not data.strip(b'\0 \r\n\t'):
            raise ValueError(f'package/{name} is empty or zeroed')
        rt[name] = data
    for name in ('cognac-settings.json', 'cognac-runtime.json', 'cognac-features.json'):
        json.loads(rt[name].decode('utf-8-sig'))
    exe = (root / 'target/release/Cognac.exe').read_bytes()
    check_program(exe)
    rt['bin/Cognac.exe'] = exe
    rt['LICENSE.txt'] = (root / 'LICENSE').read_bytes()
    rt['BUILD.txt'] = (
        f'Cognac v{RUNTIME_VERSION} - City\n'
        f'Cognac.exe SHA-256: {digest(exe).upper()}\n'
        f'Modified LarpCity / VIctory runtime. GPL-3.0-or-later.\nSource: {SOURCE}\n'
    ).encode()
    rt['README-FIRST.txt'] = (
        f'Cognac City {RUNTIME_VERSION} | Windows x64\n\n'
        f'Select this runtime folder in Cognac Launcher {launcher_version} or newer.\n'
        'In Components, install Direct3D 12 Agility and NVIDIA DLSS (default) or AMD FidelityFX for FSR.\n'
        'Select your own game directory and upscaler in Settings. No game files are included.\n'
        'For batch launches after installing dependencies, run configure.cmd then Cognac.bat.\n'
        'Keep your data directory when changing versions. Use a new folder for a fresh installation.\n'
        f'Source code and license: {SOURCE}\n'
    ).encode()
    shaders = read_shaders(root)
    rt.update({'bin/shader-replace/' + name: data for name, data in shaders.items()})
    # Launcher 1.3.0 checks the flat set. All variants are in SHA256SUMS.txt.
    rt['tools/cognac-shaders.json'] = (
        json.dumps({name: digest(data) for name, data in shaders.items() if '/' not in name}, indent=2) + '\n').encode()
    return rt


def main(launcher, sdl, launcher_sha256):
    verify(launcher, launcher_sha256)
    match = re.fullmatch(r'Cognac-(\d+\.\d+\.\d+)-win64-portable\.zip', launcher.name)
    if not match:
        raise ValueError(f'Not a launcher release archive: {launcher.name}')
    launcher_version = match.group(1)
    rt = runtime_files(ROOT, launcher_version)
    rt['bin/SDL3.dll'], rt['bin/SDL3-LICENSE.txt'] = sdl_files(sdl)
    for name, data in rt.items():
        if re.search(rb'[a-z]:[\\/]users[\\/]', data.replace(b'\0', b''), re.I):
            raise ValueError(f'Local profile path in {name}')
    dist = launcher.parent
    standalone = dist / f'Cognac-runtime-{RUNTIME_VERSION}-win64.zip'
    bundle = dist / f'Cognac-{launcher_version}-with-runtime-{RUNTIME_VERSION}-win64.zip'
    archive(standalone, 'runtime/', rt)
    with ZipFile(launcher) as z:
        files = {name.removeprefix('Cognac/'): z.read(name) for name in z.namelist()
                 if name.startswith('Cognac/') and not name.endswith('/')
                 and not name.startswith('Cognac/runtime/') and name != 'Cognac/SHA256SUMS.txt'}
    files['README.md'] = (ROOT.parent / 'README.md').read_bytes()
    files.update({'runtime/' + k: v for k, v in rt.items()})
    files['runtime/SHA256SUMS.txt'] = checksums(rt)
    archive(bundle, 'Cognac/', files)
    (dist / f'Cognac-runtime-{RUNTIME_VERSION}-SHA256SUMS.txt').write_bytes(
        checksums({p.name: p.read_bytes() for p in (bundle, standalone)}))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('launcher', type=Path)
    parser.add_argument('sdl', type=Path)
    parser.add_argument('--launcher-sha256', required=True, help="the launcher archive's SHA-256 (build_release.py)")
    args = parser.parse_args()
    main(args.launcher, args.sdl, args.launcher_sha256.lower())
