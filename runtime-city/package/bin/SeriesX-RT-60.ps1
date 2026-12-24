# Series X, ray tracing, DLSS K with neural rendering, 1536x864 into 2560x1440 (60%): since 1.4.2.1 this is the profile
# "RTX 3060 - 1440p RT" of the launcher, and this file only starts it for one run. cognac-settings.json is not changed.
param(
    [switch]$Intro, [switch]$CardTimes, [string[]]$Set = @(), [string]$Label = 'SeriesX-RT-DLSS5-60', [string]$GameDirectory
)
$ErrorActionPreference = 'Stop'
$start = @{ RTX3060RT = $true; Intro = $Intro; CardTimes = $CardTimes; Set = $Set; Label = $Label }
if ($GameDirectory) { $start.GameDirectory = $GameDirectory }
& (Join-Path $PSScriptRoot 'launch.ps1') @start
exit $LASTEXITCODE
