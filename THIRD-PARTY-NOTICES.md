# Third-party notices

The Cognac Launcher is licensed GPL-3.0-or-later (`LICENSE`). The portable package also contains:

## Python 3.14.6

`python\`: CPython for Windows (64-bit), copied from the python.org distribution, without its test suites, IDLE,
pip's installer and the turtle demos. Licensed under the Python Software Foundation License Version 2; the full text,
with the licences of the libraries Python bundles (among them OpenSSL, libffi, SQLite, zlib, Tcl/Tk, expat, bzip2,
xz, mpdecimal), is in `python\LICENSE.txt`.

## Microsoft Visual C++ runtime

`python\vcruntime140.dll`, `python\vcruntime140_1.dll`: part of the Python distribution above, redistributed with
it under the Microsoft Visual C++ Redistributable terms.

## Microsoft Edge WebView2 loader

`CognacLauncher.exe` contains the WebView2 loader library, statically linked from Microsoft's WebView2 SDK:
Copyright (C) Microsoft Corporation. All rights reserved. Redistribution and use in source and binary forms are
permitted under the conditions of the SDK's BSD-style licence (`docs\WebView2-LICENSE.txt`). The WebView2 Runtime
itself is part of Windows and not of this package.

## Fonts

`launcher\native\fonts`: under the SIL Open Font License 1.1; each font's licence file is next to it.

## Not included

No runtime (Leonida, VIctory or a fork), no NVIDIA or AMD SDK file, and nothing of any game is part of this package.
