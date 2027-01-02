#requires -Version 7.2
[CmdletBinding()]
param(
    [string]$TargetRoot = (Join-Path $PSScriptRoot 'out\target'),
    [string]$Output = (Join-Path $PSScriptRoot 'out\release'),
    [string]$AgilityPackage = (Join-Path $PSScriptRoot 'out\d3d12-1.620.2.nupkg'),
    [ValidateRange(1,64)][int]$Jobs = 4,
    [switch]$PackOnly,
    [switch]$Offline
)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$TargetRoot = [IO.Path]::GetFullPath($TargetRoot)
$Output = [IO.Path]::GetFullPath($Output)
$AgilityPackage = [IO.Path]::GetFullPath($AgilityPackage)
$version = (Select-String -LiteralPath "$root\launcher\Cargo.toml" -Pattern '^version = "([0-9]+\.[0-9]+\.[0-9]+)"').Matches[0].Groups[1].Value
if (!$version) { throw 'Cannot determine the launcher version' }
$zip = Join-Path $Output "Congac-$version-win64-portable.zip"
$sums = Join-Path $Output 'SHA256SUMS.txt'
if ((Test-Path -LiteralPath $zip) -or (Test-Path -LiteralPath $sums)) {
    throw "Use a new -Output directory. A release already exists in $Output"
}

function Invoke-CongacBuild {
    param([string]$Workspace, [string]$Folder, [string[]]$Packages)
    Push-Location -LiteralPath (Join-Path $root $Workspace)
    try {
        $env:CARGO_TARGET_DIR = Join-Path $TargetRoot $Folder
        $argsList = @('build','--locked','--release','-j',"$Jobs")
        if ($Offline) { $argsList += '--offline' }
        foreach ($p in $Packages) { $argsList += @('-p', $p) }
        & cargo @argsList
        if ($LASTEXITCODE -ne 0) { throw "Build failed in $Workspace" }
    } finally {
        Pop-Location
    }
}

& python (Join-Path $root 'scripts/release.py') --check
if ($LASTEXITCODE -ne 0) { throw 'The sources do not agree on the release' }

if (!$PackOnly) {
    if (!$env:RC) { $env:RC = (Get-Command rc.exe -ErrorAction Stop).Source }
    if (!$env:DXC) { $env:DXC = (Get-Command dxc.exe -ErrorAction Stop).Source }
    $env:CONGAC_BUILD_ID = "v$version"
    $env:CARGO_PROFILE_RELEASE_LTO = 'thin'
    $env:CARGO_PROFILE_RELEASE_DEBUG = '0'
    $env:CARGO_PROFILE_RELEASE_STRIP = 'debuginfo'
    $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '12'
    $env:CARGO_ENCODED_RUSTFLAGS = @('-C','target-cpu=x86-64-v3',
        "--remap-path-prefix=$root=.", "--remap-path-prefix=$($root.Replace('\','/'))=.",
        "--remap-path-prefix=$env:USERPROFILE\.cargo=cargo",
        "--remap-path-prefix=$env:USERPROFILE\.rustup=rustup") -join [char]31
    try {
        Invoke-CongacBuild -Workspace launcher -Folder launcher -Packages congac-launcher
        Invoke-CongacBuild -Workspace native -Folder native -Packages tequila-game,larp-pack
        Invoke-CongacBuild -Workspace translator -Folder translator -Packages larp
        Invoke-CongacBuild -Workspace third_party\jf-pc-native-controls -Folder third_party -Packages native-mod
    } finally {
        Remove-Item Env:\CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
    }
}
$agilityHash = '70489669C2BBEAF318B62D72B0AC3E753D521387BFC848C9763791C4E920BFCC'
if (!(Test-Path -LiteralPath $AgilityPackage -PathType Leaf)) {
    if ($Offline) { throw 'Provide the Microsoft.Direct3D.D3D12 1.620.2 package via -AgilityPackage.' }
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($AgilityPackage))
    Invoke-WebRequest -Uri 'https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/1.620.2/microsoft.direct3d.d3d12.1.620.2.nupkg' -OutFile $AgilityPackage -TimeoutSec 180
}
if ((Get-FileHash -LiteralPath $AgilityPackage -Algorithm SHA256).Hash -ne $agilityHash) {
    throw 'Unexpected Direct3D runtime package hash'
}
# The documents, the version in every place that states it and the contents are checked there: it packs nothing that lacks one.
& python (Join-Path $root 'scripts/release.py') --pack $TargetRoot $AgilityPackage $Output
if ($LASTEXITCODE -ne 0) { throw 'The release is not complete' }
