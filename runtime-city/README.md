# Cognac City Runtime 1.4.3.1

Windows x64 compatibility runtime for the Cognac launcher. This is a modified fork of [LarpCity](https://github.com/larpcity/larp), based on VIctory. The original project documentation is preserved in [UPSTREAM.md](UPSTREAM.md). The fork adds Cognac branding, City graphics profiles, shader and pipeline cache changes, diagnostics and launcher integration. See [LICENSE](LICENSE) for the GPL-3.0-or-later terms. The runtime contains no game files.

## Runtime settings

Cognac uses the COGNAC_ prefix for runtime environment variables.
Set COGNAC_UPSCALER_SCALE=0.5 as a one-run override with
bin/launch.ps1 -CognacMode clear -Set COGNAC_UPSCALER_SCALE=0.5.
See [environment variables](docs/environment-variables.md) for the full list.
The launcher still reads legacy keys in user.env, user.ps1 and -Set overrides
when upgrading an existing package.

## Building on Windows

Use a clean checkout of the tag runtime-v1.3.1.5, Rust with the MSVC target, Visual Studio C++ Build Tools and a Windows SDK with x64 rc.exe and dxc.exe. From this directory run the following command.

~~~powershell
powershell -NoProfile -File .\build-city.ps1
~~~

The executable is written to target/release/Cognac.exe. The build also produces target/shader-replace, including variant subdirectories. Copy the contents of package into a new runtime directory, then copy the executable to runtime/bin and the entire shader-replace directory to runtime/bin/shader-replace. Include LICENSE as runtime/LICENSE.txt. The packaging script creates the hashes for launcher diagnostics.

## Packaging the Windows release

With Python 3.12+, run the command below in this directory. Use the unmodified launcher 1.3.0 portable archive and the SDL3 3.4.20 Windows x64 ZIP from [SDL releases](https://github.com/libsdl-org/SDL/releases/tag/release-3.4.20). Both input hashes are pinned. Use a clean build directory to avoid stale shader files.

~~~powershell
python package-city.py ..\dist\Cognac-1.3.0-win64-portable.zip C:\Downloads\SDL3-3.4.20-win32-x64.zip
~~~

The two output archives and their SHA-256 file are written next to the launcher ZIP. SDL3 is distributed with its own license. Use the launcher's Components page for Direct3D 12 Agility and your chosen upscaler. Game files, mods, machine-specific caches and saved games are not distributed.
