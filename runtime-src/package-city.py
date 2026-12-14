"""Package a clean, locked City build. Never read a live installation."""
from hashlib import sha256
import json
from pathlib import Path
import re
import sys
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parent
SOURCE = 'https://github.com/tsyeyeywy-jpg/VictoriaEngine/tree/runtime-v1.3.1.5/runtime-src'
PACKAGE = (
    'victoria-settings.json', 'victoria-runtime.json', 'VictoriaEngine.bat',
    'series-s-city-clear.cmd', 'configure.cmd', 'bin/configure.ps1', 'bin/launch.ps1',
    'tools/presets/settings-city-v2.ini', 'tools/presets/settings-city-clear.ini',
)


def digest(data):
    return sha256(data).hexdigest()


def verify(path, expected):
    if digest(path.read_bytes()) != expected:
        raise ValueError(f'Unexpected SHA-256 for {path.name}')


def checksums(files):
    return ''.join(f'{digest(data)}  {name}\n' for name, data in sorted(files.items())).encode()


def archive(path, prefix, files):
    with ZipFile(path, 'w', ZIP_DEFLATED, compresslevel=7) as z:
        for name, data in sorted(files.items()):
            z.writestr(prefix + name, data)
        z.writestr(prefix + 'SHA256SUMS.txt', checksums(files))
    print(path.name, path.stat().st_size, digest(path.read_bytes()))


def main(launcher, sdl):
    verify(launcher, '288ddf2730836cf1feeff05ed4924bd212ea3158b6463ffe83f1d4a2badf118a')
    verify(sdl, '368bed8b24e44ad9ea372990814f2343fcfb9e468abb7f8f4a3bc146c7304752')
    rt = {name: (ROOT / 'package' / name).read_bytes() for name in PACKAGE}
    exe = (ROOT / 'target/release/VictoriaEngine.exe').read_bytes()
    rt['bin/VictoriaEngine.exe'] = exe
    rt['LICENSE.txt'] = (ROOT / 'LICENSE').read_bytes()
    rt['BUILD.txt'] = (
        'VictoriaEngine v1.3.1.5 - City\n'
        f'VictoriaEngine.exe SHA-256: {digest(exe).upper()}\n'
        f'Modified LarpCity / VIctory runtime. GPL-3.0-or-later.\nSource: {SOURCE}\n'
    ).encode()
    rt['README-FIRST.txt'] = (
        'VictoriaEngine City 1.3.1.5 | Windows x64\n\n'
        'Select this runtime folder in VictoriaEngine Launcher 1.3.0 or newer.\n'
        'In Components, install Direct3D 12 Agility and NVIDIA DLSS (default) or AMD FidelityFX for FSR.\n'
        'Select your own game directory and upscaler in Settings. No game files are included.\n'
        'For batch launches after installing dependencies, run configure.cmd then VictoriaEngine.bat.\n'
        'Keep your data directory when changing versions. Use a new folder for a fresh installation.\n'
        f'Source code and license: {SOURCE}\n'
    ).encode()
    with ZipFile(sdl) as z:
        rt['bin/SDL3.dll'] = z.read('SDL3.dll')
        rt['bin/SDL3-LICENSE.txt'] = z.read('LICENSE.txt')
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
        raise ValueError('Expected a complete, clean City 1.3.1.5 shader build')
    rt['tools/victoria-shaders.json'] = (json.dumps(hashes, indent=2) + '\n').encode()
    for name, data in rt.items():
        if re.search(rb'[a-z]:[\\/]users[\\/]', data.replace(b'\0', b''), re.I):
            raise ValueError(f'Local profile path in {name}')
    dist = launcher.parent
    standalone = dist / 'VictoriaEngine-runtime-1.3.1.5-win64.zip'
    bundle = dist / 'VictoriaEngine-1.3.0-with-runtime-1.3.1.5-win64.zip'
    archive(standalone, 'runtime/', rt)
    with ZipFile(launcher) as z:
        files = {name.removeprefix('VictoriaEngine/'): z.read(name) for name in z.namelist()
                 if name.startswith('VictoriaEngine/') and not name.endswith('/')
                 and not name.startswith('VictoriaEngine/runtime/') and name != 'VictoriaEngine/SHA256SUMS.txt'}
    files['README.md'] = (ROOT.parent / 'README.md').read_bytes()
    files.update({'runtime/' + k: v for k, v in rt.items()})
    files['runtime/SHA256SUMS.txt'] = checksums(rt)
    archive(bundle, 'VictoriaEngine/', files)
    (dist / 'VictoriaEngine-runtime-1.3.1.5-SHA256SUMS.txt').write_bytes(
        checksums({p.name: p.read_bytes() for p in (bundle, standalone)}))


if __name__ == '__main__':
    main(Path(sys.argv[1]), Path(sys.argv[2]))
