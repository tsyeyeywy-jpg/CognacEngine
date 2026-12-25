"""Package a clean, locked City build. Never read a live installation.

    python package-city.py <Cognac-<launcher>-win64-portable.zip> <SDL3 zip | runtime zip> --launcher-sha256 HEX

The launcher archive is the one tools/build_release.py made for this release; its SHA-256 is pinned with
--launcher-sha256 (printed by build_release.py). SDL3.dll comes from the SDL3 release archive (pinned by its published
hash below) or from an earlier Cognac runtime archive; either way the DLL and its licence must be the exact
files pinned below, the ones every runtime since 1.3.1.5 ships.
"""
from hashlib import sha256
import json
from pathlib import Path
import re
import sys
import argparse
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parent
RUNTIME_VERSION = '1.4.3.1'
SOURCE = 'https://github.com/tsyeyeywy-jpg/CognacEngine/tree/v1.6.9/runtime-city'
SDL3_SHA256 = '368bed8b24e44ad9ea372990814f2343fcfb9e468abb7f8f4a3bc146c7304752'
SDL3_DLL_SHA256 = '66844f10251cc1c10619ed5d8e4e3224f564900ee6d69ba87d63de782addae40'
SDL3_LICENSE_SHA256 = '1c040b8271b37e5076359f8fd54240e371114112924d2df81ef87c7d6a1dfdfd'
PACKAGE = (
    'cognac-settings.json', 'cognac-runtime.json', 'cognac-features.json', 'Cognac.bat',
    'series-s-city-clear.cmd', 'configure.cmd', 'bin/configure.ps1', 'bin/launch.ps1',
    'bin/SeriesX-RT-60.ps1', 'bin/Compare-RT-NR.ps1', 'bin/City-Benchmark.ps1', 'tools/session_report.py',
    'tools/slow_frames.py', 'tools/city_report.py',
    'tools/ab/A-DLSS-RT-NR.cmd', 'tools/ab/B-DLSS-RT.cmd', 'tools/ab/C-DLSS-NR.cmd', 'tools/ab/D-DLSS.cmd',
    'tools/presets/settings-city-v2.ini', 'tools/presets/settings-city-clear.ini', 'tools/presets/settings-metro.ini',
    'tools/presets/settings-street.ini', 'tools/presets/settings-series-x-performance.ini',
    'tools/presets/settings-ps5-pro.ini',
    'tools/presets/settings-1440p-balanced.ini', 'tools/presets/settings-1440p-quality.ini',
    'tools/presets/settings-rtx3060-1440p-rt.ini', 'tools/presets/settings-rtx3060-1440p.ini',
    'tools/presets/settings-rtx3060-1440p-quality.ini',
    'tools/presets/settings-city-stable-20.ini', 'tools/presets/settings-city-quality.ini',
    'tools/presets/settings-city-performance.ini', 'tools/presets/settings-city-smooth-40.ini',
    'tools/presets/settings-city-smooth-60.ini', 'tools/presets/settings-city-stable-25.ini',
)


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


def checksums(files):
    return ''.join(f'{digest(data)}  {name}\n' for name, data in sorted(files.items())).encode()


def archive(path, prefix, files):
    with ZipFile(path, 'w', ZIP_DEFLATED, compresslevel=7) as z:
        for name, data in sorted(files.items()):
            z.writestr(prefix + name, data)
        z.writestr(prefix + 'SHA256SUMS.txt', checksums(files))
    print(path.name, path.stat().st_size, digest(path.read_bytes()))


def main(launcher, sdl, launcher_sha256):
    verify(launcher, launcher_sha256)
    match = re.fullmatch(r'Cognac-(\d+\.\d+\.\d+)-win64-portable\.zip', launcher.name)
    if not match:
        raise ValueError(f'Not a launcher release archive: {launcher.name}')
    launcher_version = match.group(1)
    rt = {name: (ROOT / 'package' / name).read_bytes() for name in PACKAGE}
    exe = (ROOT / 'target/release/Cognac.exe').read_bytes()
    rt['bin/Cognac.exe'] = exe
    rt['Inter-LICENSE.txt'] = (ROOT / 'crates/larp-hle/assets/fonts/Inter-LICENSE.txt').read_bytes()
    rt['F9-FONTS-LICENSE.txt'] = (ROOT / 'crates/larp-gpu/assets/fonts/OFL.txt').read_bytes()
    rt['LICENSE.txt'] = (ROOT / 'LICENSE').read_bytes()
    rt['BUILD.txt'] = (
        f'Cognac v{RUNTIME_VERSION} - City PERFORMANCE OVERHAUL\n'
        f'Cognac.exe SHA-256: {digest(exe).upper()}\n'
        f'Modified LarpCity / VIctory runtime. GPL-3.0-or-later.\nSource: {SOURCE}\n'
    ).encode()
    rt['README-FIRST.txt'] = (
        f'Cognac City {RUNTIME_VERSION} | Windows x64\n\n'
        f'Select this runtime folder in Cognac Launcher {launcher_version} or newer.\n'
        'F10 opens settings. Use Ctrl+F to search, M to toggle advanced options, and Tab to change sections.\n'
        'In Components, install Direct3D 12 Agility and NVIDIA DLSS (default) or AMD FidelityFX for FSR.\n'
        'Optional DLSS Frame Generation 2x on RTX 30 uses the third-party MFG-Unlocker with Streamline.\n'
        'Frame Warp and DLSS 5 require separate local models. Store add-ons require matching Store licenses.\n'
        'Select your own game directory and upscaler in Settings. No game files are included.\n'
        'For batch launches after installing dependencies, run configure.cmd then Cognac.bat.\n'
        'Keep your data directory when changing versions. Use a new folder for a fresh installation.\n'
        f'Source code and license: {SOURCE}\n'
    ).encode()
    rt['bin/SDL3.dll'], rt['bin/SDL3-LICENSE.txt'] = sdl_files(sdl)
    folder = ROOT / 'target/shader-replace'
    hashes = {}
    for file in sorted(folder.rglob('*')):
        if not file.is_file():
            continue
        name = file.relative_to(folder).as_posix()
        if not re.fullmatch(r'(?:nvidia-od/)?(?:heap-2097152/)?[\w.-]+\.(?:dxil|interface|views)', name):
            raise ValueError(f'Unexpected shader output {name}')
        data = file.read_bytes()
        rt['bin/shader-replace/' + name] = data
        # Launcher 1.3.0 checks the flat set. All variants are in SHA256SUMS.txt.
        if '/' not in name:
            hashes[name] = digest(data)
    if len(hashes) != 158 or len([k for k in rt if k.endswith('.dxil')]) != 176:
        raise ValueError(f'Expected a complete, clean City {RUNTIME_VERSION} shader build')
    rt['tools/cognac-shaders.json'] = (json.dumps(hashes, indent=2) + '\n').encode()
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
