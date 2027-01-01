# Building Congac on Windows

Use a Windows x64 host, PowerShell 7.2 or newer, Git, Rust with the MSVC target, Visual Studio C++ build tools, Python 3, CMake and the Windows SDK with `rc.exe` and `dxc.exe`. The translation and controls workspaces specify a Rust toolchain in their respective `rust-toolchain.toml` files. Run these commands from a Developer PowerShell with the SDK tools on PATH.

## Portable build

```powershell
git clone https://github.com/tsyeyeywy-jpg/CognacEngine.git
Set-Location -LiteralPath .\CognacEngine
Get-Command cargo, python, rc.exe, dxc.exe
pwsh -NoProfile -File .\build.ps1 -Jobs 4
```

If the SDK executables are outside PATH, set `RC` and `DXC` to their full paths in the build shell. The script compiles four locked Cargo workspaces, includes compiled shader replacements, checks the pinned Microsoft.Direct3D.D3D12 package and writes a portable ZIP plus `SHA256SUMS.txt` to `out/release/`. Use a new `-Output` folder for another run. The release targets x86-64-v3.

For offline packaging, cache the locked crates and Rust toolchains first. Supply the unmodified [Microsoft.Direct3D.D3D12 1.620.2 package](https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.620.2) with `-AgilityPackage` and add `-Offline`. The script verifies the package before extracting any files. No game installation is required to compile or package the launcher.

## Tests

Run the launcher suite and selected graphics, overlay and frame-pacing checks from the repository root.

```powershell
Push-Location -LiteralPath .\launcher
cargo test --release --locked -- --test-threads=1
Pop-Location

Push-Location -LiteralPath .\native
cargo test --release --locked -p tequila-pc --lib -- panels::tequila panels::f1 settings::tests render::upscaler::tests output_preview_tracks scale::tests scene::tests scene::bench::tests render::pace::tests render::frames::tests settings::held::tex_upgrades::tests render::unlock::tests render::neural::tests render::frame_table::tests --test-threads=1
Pop-Location
```

The optional network check is `cargo test --release --locked check_live_github_release_feed -- --ignored --nocapture` in `launcher/`. It verifies that the stable release contains the expected portable archive and checksum entry.

## Local runtime files

The launcher builds the local Windows program and render pack after the user selects a compatible title. Keep these generated files in the installation directory. The packaging script copies an explicit set of release files from the build outputs. It never packages a user's installation.

On a clean machine, extract the ZIP, launch `congac-launcher.exe`, check the **Updates** tab and follow the [quick start](Quickstart.md). Use **Components → Libraries** for optional runtimes. The [component manifest](../launcher/src/components.json) lists each install directory, dependency and file digest. The launcher checks the signature and publisher for vendor files. The optional unsigned openNR model has its own directory and is excluded from automatic recommendations.

For a frame trace choose **Components → DLSS 5 → Run benchmark**. The launcher compares the first 150 seconds of eligible gameplay in two runs. Keep the scene, display settings and GPU constant. In a frame table, `nr_dispatch` records the successful model evaluation since the previous presentation (0 for none, 1 for NGX, 2 for openNR). The result file records the first successful openNR evaluation. It does not indicate sustained performance.
