# Reproducible x64 build for the optional local story menu. No game or saves required.
param([string]$Out = (Join-Path $env:TEMP 'CognacStory-0281'))
$ErrorActionPreference='Stop'
[void][IO.Directory]::CreateDirectory($Out)
$Out=(Resolve-Path -LiteralPath $Out).Path
$vh=Join-Path $Out 'sdk-0.28.1'
$assets=Join-Path $Out 'mods'
$fonts=Join-Path $PSScriptRoot '..\..\runtime-src\crates\larp-hle\assets\fonts'
$vswhere=Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs=& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$vs) { throw 'MSVC x64 tools required' }
function Get-StoryDependency([string]$Path,[string]$Url,[string]$Digest) {
    if (!(Test-Path -LiteralPath $Path)) { Invoke-WebRequest -Uri $Url -OutFile $Path }
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Digest) { throw "Unexpected hash for $Path" }
}
$zip=Join-Path $Out 'vicehook.zip'
Get-StoryDependency $zip 'https://github.com/0x000NULL/vicehook/releases/download/v0.28.1/ViceHook-0.28.1-windows-x64.zip' '1f680106b9502a3d7cdaec89749875ab07e2cb22f9b08ca73a4272abf6870834'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$bundle=[IO.Compression.ZipFile]::OpenRead($zip)
try {
    foreach ($item in @('SDK/inc/main.h','SDK/inc/nativecaller.h','SDK/inc/natives.h','SDK/inc/types.h','SDK/lib/ViceHook.lib','bin/ViceHook.dll','LICENSE','NOTICE.md')) {
        $to=Join-Path $vh $item
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to))
        [IO.Compression.ZipFileExtensions]::ExtractToFile($bundle.GetEntry($item),$to,$true)
    }
} finally { $bundle.Dispose() }
Get-StoryDependency "$vh\storylist.h" 'https://raw.githubusercontent.com/0x000NULL/vicehook/v0.28.1/menu/storylist.h' '1d53c97688747b259153175ad6ee83e76f4aaff0f2410c73e4eaf4f74c676f07'
Get-StoryDependency "$vh\spawnlist.h" 'https://raw.githubusercontent.com/0x000NULL/vicehook/v0.28.1/menu/spawnlist.h' '392451bdd7480cd792a9a460603574c4dad75be7104f7ea448226e6f31382733'
Get-StoryDependency "$vh\weaponlist.h" 'https://raw.githubusercontent.com/0x000NULL/vicehook/v0.28.1/menu/weaponlist.h' 'a3f42540f2538bf5f22e1e671054533e1820cedfab22b931f4e406dd055dd1d8'
[void][IO.Directory]::CreateDirectory("$assets\Story")
Copy-Item -LiteralPath "$vh\bin\ViceHook.dll","$vh\LICENSE","$vh\NOTICE.md" -Destination $assets -Force
Copy-Item -LiteralPath "$fonts\Inter-Regular.ttf","$fonts\Inter-SemiBold.ttf","$fonts\Inter-LICENSE.txt" -Destination "$assets\Story" -Force
$cmd=Join-Path $Out 'build-story.cmd'
@"
@echo off
call "$vs\VC\Auxiliary\Build\vcvars64.bat" >nul
if errorlevel 1 exit /b 1
cd /d "$Out"
cl /nologo /std:c++20 /utf-8 /EHsc /MT /O2 /W4 /bigobj /I"$vh" /I"$vh\SDK\inc" "$PSScriptRoot\story.cpp" /LD /link /OUT:"$assets\CognacStory.asi" "$vh\SDK\lib\ViceHook.lib" user32.lib
if errorlevel 1 exit /b 1
cl /nologo /std:c++20 /utf-8 /EHsc /MT /O2 /W4 /bigobj /I"$vh" /I"$vh\SDK\inc" "$PSScriptRoot\test.cpp" /Fe:"$Out\story-tests.exe" /link user32.lib gdi32.lib gdiplus.lib
if errorlevel 1 exit /b 1
"$Out\story-tests.exe"
"@ | Set-Content -LiteralPath $cmd -Encoding OEM
& $cmd
if ($LASTEXITCODE -ne 0) { throw "Story build or tests failed ($LASTEXITCODE)" }
