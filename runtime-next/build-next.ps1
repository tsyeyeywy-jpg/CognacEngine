# Cognac Next: the release build of the program, target\release\Cognac.exe, and of the replacement shaders.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File build-next.ps1 [-BuildId <id>] [-Offline]
#
# Run in a new Windows PowerShell session with Rust (rust-toolchain.toml pins the toolchain), MSVC and the Windows
# SDK installed. Nothing is fetched but the locked crates, by cargo from crates.io; -Offline takes them from
# cargo's own cache and touches no network at all.
#
# The compiler flags are those of VODKA's own published builds (scripts\build-release.ps1, "vodka.exe: fat LTO and
# one codegen unit, as the published builds are"): target-cpu=x86-64-v3, fat link-time optimisation, one codegen
# unit. An x86-64-v3 program needs a CPU with AVX2 (as the title itself does); the program then holds the mark
# VODKA-CPU:x86-64-v3; and does not check the CPU itself. The two --remap-path-prefix flags keep the folder of this
# PC's user out of the program, as runtime-src\build-city.ps1 does for the stable runtime; they stand in
# CARGO_ENCODED_RUSTFLAGS with the target CPU because that variable, where set, is read in place of RUSTFLAGS.
# (The folder this tree is built in is still named in the program: VODKA keeps it for its check that game data is
# never written into the source tree, crates\larp-core\src\policy.rs, and the vendored opus sources name their
# files in their assertions.)
#
# Afterwards: python -I -X utf8 package-next.py --out <new folder>
param(
    [string]$BuildId = '',
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$kit = 'C:/Program Files (x86)/Windows Kits/10/bin/*/x64'
$env:RC = (Get-ChildItem "$kit/rc.exe" | Select-Object -Last 1).FullName
if (-not $env:RC) { throw 'Windows SDK rc.exe is required' }
# apps\larp\build.rs compiles shaders\replace\*.hlsl with the SDK's DXC.
if (-not $env:DXC) { $env:DXC = (Get-ChildItem "$kit/dxc.exe" | Select-Object -Last 1).FullName }
if (-not $env:DXC) { throw 'Windows SDK dxc.exe is required' }
if (-not $BuildId) { $BuildId = 'cognac-next-18b1fcf3b8c0-' + (Get-Date).ToUniversalTime().ToString('yyyyMMddHHmmss') }
if ($BuildId -notmatch '^[0-9A-Za-z._-]{1,80}$') { throw "-BuildId takes letters, digits, '.', '_' and '-': $BuildId" }
$env:VODKA_BUILD_ID = $BuildId
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
Remove-Item -LiteralPath Env:RUSTFLAGS -ErrorAction SilentlyContinue
$env:CARGO_ENCODED_RUSTFLAGS = ('-C', 'target-cpu=x86-64-v3',
    "--remap-path-prefix=$env:USERPROFILE=/builder", "--remap-path-prefix=$((Get-Location).Path)=/src") -join [char]31
$cargo = @('build', '--locked', '--release', '-p', 'larp', '--bin', 'Cognac')
if ($Offline) { $cargo += '--offline' }
Write-Host "cargo $($cargo -join ' ')    (target-cpu=x86-64-v3, fat LTO, one codegen unit; build $BuildId)"
cargo @cargo
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# What was built: the program is this build's, an x86-64-v3 one, and names no folder of this PC's user.
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }
$exe = Join-Path $target 'release\Cognac.exe'
$bytes = [IO.File]::ReadAllBytes($exe)
$text = [Text.Encoding]::GetEncoding(28591).GetString($bytes)
foreach ($mark in "VODKA-BUILD-ID:$BuildId;", 'VODKA-CPU:x86-64-v3;', 'Cognac build') {
    if ($text.IndexOf($mark, [StringComparison]::Ordinal) -lt 0) { throw "$exe does not hold '$mark': not this build" }
}
# Looked for as the program's own text and as Windows keeps text (two bytes a letter): a users folder on any drive,
# with either slash, and this user's own folder by its whole path.
$wide = $text.Replace([string][char]0, '')
$found = @()
foreach ($name in @(':\Users\', ':/Users/', $env:USERPROFILE, $env:USERPROFILE.Replace('\', '/')) | Select-Object -Unique) {
    foreach ($where in $text, $wide) {
        $at = $where.IndexOf($name, [StringComparison]::OrdinalIgnoreCase)
        if ($at -ge 0) { $found += "'$name' at $at"; break }
    }
}
if ($found.Count) { throw "$exe names a users folder ($($found -join ', ')): the --remap-path-prefix flags did not take" }
$hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
Write-Host "Cognac.exe $($bytes.Length) bytes, SHA-256 $hash"
Write-Host "build $BuildId; x86-64-v3, fat LTO, one codegen unit; no users folder named in the program"
exit 0
