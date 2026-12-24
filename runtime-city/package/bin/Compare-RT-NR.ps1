# One run of the comparison ray tracing x DLSS 5 (neural rendering), everything else the same:
#   A  DLSS + ray tracing + neural rendering      B  DLSS + ray tracing
#   C  DLSS + neural rendering                    D  DLSS alone
# 2560x1440 from 1536x864, the profile "RTX 3060 - 1440p RT", no adaptive steps, and the frame cap at 60 so that it
# hides no difference. Nothing is written to cognac-settings.json. Load the same save, stand at the same spot with
# the same weather for two minutes in each run. The logs go to logs\runs\<time>_RTNR-<case>;
# tools\session_report.py puts them side by side.
param(
    [Parameter(Mandatory)][ValidateSet('A', 'B', 'C', 'D')][string]$Case,
    [string]$GameDirectory, [switch]$CardTimes, [switch]$WhatIfOnly
)
$ErrorActionPreference = 'Stop'
$rays = if ($Case -in 'A', 'B') { '1' } else { '0' }
$neural = if ($Case -in 'A', 'C') { '1' } else { '0' }
$start = @{
    RTX3060RT = $true
    Label     = "RTNR-$Case"
    Set       = @("COGNAC_RAY_TRACING=$rays", "COGNAC_NEURAL_RENDERING=$neural", 'COGNAC_FIXED_QUALITY=1', 'COGNAC_FRAME_RATE=60')
}
if ($GameDirectory) { $start.GameDirectory = $GameDirectory }
if ($CardTimes) { $start.CardTimes = $true }
Write-Host "Case ${Case}: ray tracing $rays, neural rendering $neural"
if ($WhatIfOnly) { $start.Set; return }
& (Join-Path $PSScriptRoot 'launch.ps1') @start
exit $LASTEXITCODE
