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

# Use a new staging directory for every package. Never package an installation.
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$TargetRoot = [IO.Path]::GetFullPath($TargetRoot)
$Output = [IO.Path]::GetFullPath($Output)
$AgilityPackage = [IO.Path]::GetFullPath($AgilityPackage)
$version = (Select-String -LiteralPath "$root\launcher\Cargo.toml" -Pattern '^version = "([0-9]+\.[0-9]+\.[0-9]+)"').Matches[0].Groups[1].Value
if (!$version) { throw 'Cannot determine the launcher version' }
$stage = Join-Path $Output "stage-$([guid]::NewGuid().ToString('N'))"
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
[void][IO.Directory]::CreateDirectory($stage)
function Copy-CongacArtifact {
    param([string]$Source, [string]$Destination)
    $file = Get-Item -LiteralPath $Source
    if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or !$file.Length) { throw "Invalid release input $Source" }
    $dst = Join-Path $stage $Destination
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dst))
    [IO.File]::Copy($file.FullName,$dst,$false)
}

Copy-CongacArtifact "$TargetRoot\launcher\release\congac-launcher.exe" 'congac-launcher.exe'
Copy-CongacArtifact "$TargetRoot\translator\release\congac.exe" 'congac.exe'
Copy-CongacArtifact "$TargetRoot\third_party\release\congac_controls.dll" 'bin\congac_controls.dll'
foreach ($file in 'congac_native.dll','congac-native-make.exe','congac-pack.exe') {
    Copy-CongacArtifact "$TargetRoot\native\release\$file" "native\$file"
}
Copy-CongacArtifact "$root\launcher\assets\congac.ico" 'congac.ico'
Copy-CongacArtifact "$root\docs\Quickstart.md" 'README.md'
Copy-CongacArtifact "$root\LICENSE" 'LICENSE'
Copy-CongacArtifact "$root\THIRD-PARTY-NOTICES.md" 'THIRD-PARTY-NOTICES.md'
Copy-CongacArtifact "$root\native\crates\tequila-pc\src\render\antilag-LICENSE.txt" 'native\antilag-LICENSE.txt'
foreach ($file in Get-ChildItem -LiteralPath "$root\docs\licenses" -File -Recurse) {
    Copy-CongacArtifact $file.FullName ([IO.Path]::GetRelativePath($root, $file.FullName))
}
$sourceShaders = Join-Path $root 'translator\target\shader-replace'
$compiled = @(Get-ChildItem -LiteralPath $sourceShaders -File | Where-Object {
    $_.Name -match '^[a-f0-9]{16}\.[a-z0-9_-]+\.(dxil|views|interface|cbvs|srvs|tsrvs|tuavs)$'
})
if (!$compiled.Count -or !$compiled.Where({$_.Extension -eq '.dxil'}).Count) { throw 'No compiled shaders found' }
foreach ($file in $compiled) { Copy-CongacArtifact $file.FullName "shader-replace\$($file.Name)" }

$runtime = [IO.Compression.ZipFile]::OpenRead($AgilityPackage)
try {
    $parts = @{
        'build/native/bin/x64/D3D12Core.dll' = 'D3D12\D3D12Core.dll'
        'LICENSE.txt' = 'docs\licenses\Direct3D\LICENSE.txt'
        'LICENSE-CODE.txt' = 'docs\licenses\Direct3D\LICENSE-CODE.txt'
        'distributable files.txt' = 'docs\licenses\Direct3D\distributable files.txt'
    }
    foreach ($pair in $parts.GetEnumerator()) {
        $to = Join-Path $stage $pair.Value
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to))
        $entry = $runtime.GetEntry($pair.Key) ?? $runtime.GetEntry($pair.Key.Replace(' ', '%20'))
        if (!$entry) { throw "Missing Agility file $($pair.Key)" }
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$to)
    }
    Copy-CongacArtifact "$stage\docs\licenses\Direct3D\LICENSE.txt" 'native\D3D12\LICENSE.txt'
    Copy-CongacArtifact "$stage\D3D12\D3D12Core.dll" 'native\D3D12\D3D12Core.dll'
} finally { $runtime.Dispose() }
[IO.Compression.ZipFile]::CreateFromDirectory($stage,$zip,[IO.Compression.CompressionLevel]::Optimal,$false)
$sum = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText($sums, "$sum  $([IO.Path]::GetFileName($zip))" + [Environment]::NewLine, [Text.UTF8Encoding]::new($false))
Write-Output "Built $zip with $($compiled.Count) shader files"
Write-Output "SHA-256 $sum"
