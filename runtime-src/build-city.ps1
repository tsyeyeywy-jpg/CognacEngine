# Run in a new Windows PowerShell session with Rust, MSVC and the Windows SDK installed.
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$env:RC = (Get-ChildItem 'C:/Program Files (x86)/Windows Kits/10/bin/*/x64/rc.exe' | Select-Object -Last 1).FullName
if (-not $env:RC) { throw 'Windows SDK rc.exe is required' }
$env:LARP_BUILD = 'v1.3.1.5-city'
$env:LARP_COMMIT = 'victoria-runtime-v1.3.1.5'
$env:CARGO_PROFILE_RELEASE_DEBUG = '0'
$env:CARGO_ENCODED_RUSTFLAGS = ("--remap-path-prefix=$env:USERPROFILE=/builder", "--remap-path-prefix=$((Get-Location).Path)=/src") -join [char]31
cargo build --locked --release -p larp --bin VictoriaEngine
exit $LASTEXITCODE
