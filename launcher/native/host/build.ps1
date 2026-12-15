# Builds CognacLauncher.exe: the native window of the Cognac Launcher (C++20, Win32 + WebView2).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File launcher\native\host\build.ps1 -WebView2Sdk <folder> [-Out <folder>] [-Version 1.4.0]
#
# Needs the MSVC C++ tools (Visual Studio 2022 Build Tools or newer, "Desktop development with C++"), the Windows SDK
# 10.0.26100 or newer (probe.cpp asks Direct3D 12 for what older headers do not name) and the native
# part of the WebView2 SDK: the folder that holds build\native\include\WebView2.h and
# build\native\x64\WebView2LoaderStatic.lib. That is the contents of Microsoft's NuGet package
# Microsoft.Web.WebView2 (a .nupkg is a zip). The build this repository was checked with used version 1.0.4370.26,
# package SHA-256 1c0dacac84b70109b3fd42f90c53a0ba942abc3a87590d7a4e0ccd86e4a06cf4. With -Nupkg <file> the package is
# checked against that hash and unpacked beside it first. Nothing is downloaded by this script.
#
# The loader is linked statically and the C runtime too (/MT): the result is one file that needs only the WebView2
# Runtime, which is part of Windows 11.
param(
    [string]$WebView2Sdk = $env:COGNAC_WEBVIEW2_SDK,
    [string]$Nupkg,
    [string]$Out = (Join-Path $PSScriptRoot 'build'),
    [string]$Version = '0.0.0'
)
$ErrorActionPreference = 'Stop'
$pinned = '1c0dacac84b70109b3fd42f90c53a0ba942abc3a87590d7a4e0ccd86e4a06cf4'

if ($Nupkg) {
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $Nupkg).Hash.ToLowerInvariant()
    if ($hash -ne $pinned) { throw "WebView2 package: SHA-256 $hash is not the pinned $pinned" }
    $WebView2Sdk = Join-Path (Split-Path -Parent (Resolve-Path -LiteralPath $Nupkg)) 'pkg'
    if (-not (Test-Path -LiteralPath (Join-Path $WebView2Sdk 'build\native\include\WebView2.h'))) {
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [System.IO.Compression.ZipFile]::ExtractToDirectory((Resolve-Path -LiteralPath $Nupkg), $WebView2Sdk)
    }
}
if (-not $WebView2Sdk) { throw 'Give -WebView2Sdk <folder with build\native> or -Nupkg <Microsoft.Web.WebView2 package>' }
$include = Join-Path $WebView2Sdk 'build\native\include'
$library = Join-Path $WebView2Sdk 'build\native\x64\WebView2LoaderStatic.lib'
if (-not (Test-Path -LiteralPath (Join-Path $include 'WebView2.h'))) { throw "No WebView2.h under $include" }
if (-not (Test-Path -LiteralPath $library)) { throw "No WebView2LoaderStatic.lib: $library" }
if ($Version -notmatch '^\d+\.\d+\.\d+(\.\d+)?$') { throw "-Version: digits and dots, like 1.4.0: $Version" }
$parts = @($Version.Split('.')) + @('0')
$comma = ($parts[0..3] -join ',')
$text = ($parts[0..3] -join '.')

# The newest installation that has the x64 C++ tools.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (-not (Test-Path -LiteralPath $vswhere)) { throw 'Visual Studio Build Tools are required (vswhere.exe not found)' }
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { throw 'No Visual Studio installation with the x64 C++ tools' }
$vcvars = Join-Path $vs 'VC\Auxiliary\Build\vcvars64.bat'
if (-not (Test-Path -LiteralPath $vcvars)) { throw "No vcvars64.bat under $vs" }

New-Item -ItemType Directory -Force $Out | Out-Null
$obj = Join-Path $Out 'obj'
New-Item -ItemType Directory -Force $obj | Out-Null
$exe = Join-Path $Out 'CognacLauncher.exe'
$res = Join-Path $obj 'CognacLauncher.res'
$sources = ('CognacLauncher.cpp', 'probe.cpp', 'probe_selftest.cpp' |
    ForEach-Object { "`"$(Join-Path $PSScriptRoot $_)`"" }) -join ' '
$rc = Join-Path $PSScriptRoot 'CognacLauncher.rc'

$commands = @(
    "set `"PATH=$(Split-Path -Parent $vswhere);%PATH%`"",       # vcvars64.bat looks for vswhere.exe there
    "call `"$vcvars`" >nul",
    "rc /nologo /dCOGNAC_VERSION_COMMA=$comma /dCOGNAC_VERSION_TEXT=\`"$text\`" /fo `"$res`" `"$rc`"",
    ("cl /nologo /std:c++20 /EHsc /O2 /MT /W4 /WX /utf-8 /permissive- /DUNICODE /D_UNICODE /DNDEBUG " +
     "/I `"$include`" /I `"$PSScriptRoot`" /Fo`"$obj\\`" /Fe`"$exe`" $sources `"$res`" " +
     "/link /SUBSYSTEM:WINDOWS /DYNAMICBASE /NXCOMPAT /guard:cf /Brepro `"$library`" " +
     "user32.lib gdi32.lib shell32.lib shlwapi.lib ole32.lib advapi32.lib version.lib")
)
$script = Join-Path $obj 'build.cmd'
Set-Content -LiteralPath $script -Value (@('@echo off') + ($commands | ForEach-Object { "$_ || exit /b 1" })) -Encoding ascii
Push-Location $PSScriptRoot
try {
    & cmd.exe /d /c "`"$script`""
    if ($LASTEXITCODE -ne 0) { throw "The build failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $exe).Hash
Write-Host "CognacLauncher.exe  $((Get-Item -LiteralPath $exe).Length) bytes  SHA-256 $hash"
Write-Host $exe
