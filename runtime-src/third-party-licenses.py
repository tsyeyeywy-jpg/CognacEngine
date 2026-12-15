#!/usr/bin/env python3
"""package/THIRD-PARTY-LICENSES.txt: the licences of what is compiled into Cognac.exe, for the runtime's package.

    python third-party-licenses.py            writes the file (after a change of Cargo.lock)
    python third-party-licenses.py --check    says whether the file names every crate of the lock file's versions

The crates come from `cargo tree` (the normal dependencies of the program for Windows), their texts from cargo's
registry; the C, C++ and HLSL sources kept in this repository are listed in OWN. Of a crate that offers the MIT licence
among others that one is taken. Needs cargo and the crates downloaded (a build does that); nothing is fetched."""
from pathlib import Path
import json
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
OUT = ROOT / 'package' / 'THIRD-PARTY-LICENSES.txt'
TARGET = 'x86_64-pc-windows-msvc'
# Kept in this repository: (name, where it is from, the files with its terms).
OWN = (
    ('libdeflate 1.27', 'https://github.com/ebiggers/libdeflate (decompression only)', ('third-party/libdeflate-1.27/COPYING',)),
    ('D3D12 Memory Allocator', 'https://github.com/GPUOpen-LibrariesAndSDKs/D3D12MemoryAllocator',
     ('crates/larp-gpu/d3d12ma/LICENSE.txt', 'crates/larp-gpu/d3d12ma/NOTICES.txt')),
    ('NVIDIA Image Scaling', 'https://github.com/NVIDIAGameWorks/NVIDIAImageScaling', ('crates/larp-gpu/src/nis/LICENSE.txt',)),
)
# Code of others taken over into our own sources under the MIT licence (its words are D3D12 Memory Allocator's above),
# and the projects this one is made from, under its own licence.
ADAPTED = (
    'AMD FidelityFX RCAS (crates/larp-gpu/src/sharpen/rcas.hlsl): MIT, Copyright (c) 2021 Advanced Micro Devices, Inc.',
    'AMD addrlib (crates/larp-formats/src/texture.rs): MIT, Copyright (C) 2007-2026 Advanced Micro Devices, Inc.',
    'Mesa, ACO opcode tables (crates/larp-shader/src/gfx10/opcodes.rs): MIT, Copyright (c) 2018 Valve Corporation',
    'LARP (https://github.com/larpcity/larp): GPL-3.0-or-later, the project this runtime is made from',
    'VODKA (https://github.com/skuza-oss/vodka): GPL-3.0-or-later, named beside each part taken from it',
)
RULE = '=' * 100


def crates() -> list:
    """[(name, version, licence, address, folder)] of what is compiled into the program, our own crates left out."""
    tree = subprocess.run(['cargo', 'tree', '--locked', '--offline', '-p', 'larp', '--edges', 'normal', '--target', TARGET,
                           '--prefix', 'none', '--format', '{p}|{l}|{r}'],
                          cwd=ROOT, check=True, capture_output=True, text=True, encoding='utf-8').stdout
    found = {}
    for line in tree.splitlines():
        package, licence, address = line.replace('(*)', '').split('|')
        name, version = package.split()[:2]
        if '(' in package and ':' in package:
            continue                                    # a crate of this repository
        found[name, version.lstrip('v')] = (licence.strip(), address.strip())
    meta = json.loads(subprocess.run(['cargo', 'metadata', '--locked', '--offline', '--format-version', '1',
                                      '--filter-platform', TARGET], cwd=ROOT, check=True, capture_output=True,
                                     text=True, encoding='utf-8').stdout)
    folders = {(p['name'], p['version']): Path(p['manifest_path']).parent for p in meta['packages']}
    return [(*key, *found[key], folders[key]) for key in sorted(found)]


def terms(folder: Path, licence: str) -> list:
    """The files with a crate's terms: the MIT one of several, any other text it is under as well, its notices."""
    files = [p for p in sorted(folder.iterdir()) if p.is_file()
             and re.match(r'(?i)(licen[cs]e|copying|copyright|unlicense|notice|third[_-]party)', p.name)]
    if re.search(r'\bMIT\b', licence):
        files = [p for p in files if not re.search(r'(?i)apache|unlicense|mit-?0', p.name)] or files
    return files


def text_of(path: Path) -> str:
    return '\n'.join(line.rstrip() for line in path.read_text(encoding='utf-8-sig', errors='replace').splitlines()).strip('\n')


def document() -> str:
    parts, missing = {}, []
    heads = []
    for name, version, licence, address, folder in crates():
        head = f'{name} {version}  ({licence})  {address}'
        heads.append(head)
        files = terms(folder, licence)
        if not files:
            missing.append(f'{name} {version}')
        for path in files:
            parts.setdefault((path.name if re.search('(?i)notice|third', path.name) else '', text_of(path)), []).append(f'{name} {version}')
    for name, address, files in OWN:
        heads.append(f'{name}  {address}')
        for rel in files:
            parts.setdefault(('', text_of(ROOT / rel)), []).append(name)
    out = ['Parts by others that are compiled into Cognac.exe, and their terms.', '',
           'Cognac.exe itself is free software under the GNU General Public License, version 3 or later (LICENSE.txt).',
           'SDL3.dll beside it has its own file (bin\\SDL3-LICENSE.txt). Libraries of NVIDIA, AMD, Intel and Microsoft are not part of',
           'this package: the launcher fetches them from their makers, with their own terms.', '',
           *['  ' + head for head in sorted(heads, key=str.casefold)], '',
           'Taken over into our own sources:', '', *['  ' + line for line in ADAPTED], '']
    if missing:
        out += ['Without a file of terms in the crate (the licence named above applies): ' + ', '.join(missing) + '.', '']
    for (title, text), names in sorted(parts.items(), key=lambda item: item[1][0].casefold()):
        out += [RULE, ', '.join(dict.fromkeys(names)) + (f': {title}' if title else ''), RULE, '', text, '']
    return '\n'.join(out) + '\n'


def main() -> int:
    if sys.argv[1:] == ['--check']:
        text = OUT.read_text(encoding='utf-8')
        lost = [f'{name} {version}' for name, version, *_rest in crates() if f'  {name} {version}  (' not in text]
        print('not named in the file: ' + ', '.join(lost) if lost else 'every crate is named')
        return 1 if lost else 0
    if sys.argv[1:]:
        print(__doc__)
        return 2
    text = document()
    if re.search(r'(?i)[a-z]:[\\/]users[\\/]', text):
        raise SystemExit('a path of this PC is in the text')
    OUT.write_text(text, encoding='utf-8', newline='\n')
    print(f'{OUT.name}: {len(text)} characters, {text.count(RULE) // 2} texts')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
