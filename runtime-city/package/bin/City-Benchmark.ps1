# The city benchmark: you drive, this records and counts. cognac-settings.json is not changed.
#   City-Benchmark.ps1 -City Stable25 -Pass cold      start the game with a city profile and record a drive
#                                                     (-DLSS5: with the model on from the start)
#   City-Benchmark.ps1 -Installed -Pass 1             the same with the settings of cognac-settings.json
#   City-Benchmark.ps1 -Report                        all recorded drives side by side
#   City-Benchmark.ps1 -Compare                       while a game started with -ForCompare stands in a heavy street:
#                                                     switches one option after another there and back, some five minutes
#   City-Benchmark.ps1 -City Stable20 -Find pauses    a drive that looks for the cause of pauses: every thread's stack goes to
#                                                     play.log at the first twelve frames of 110 ms and more
#   City-Benchmark.ps1 -City Stable20 -Find passes    a drive with the card's time by pass in play.log
#   City-Benchmark.ps1 -City Stable20 -Find cpu       a drive with the busiest threads' functions in samples.txt all the time
#                                                     (these cost time themselves: such runs are not in -Report)
# The same route each time: load the same save, wait half a minute, drive for three minutes and more, quit the game.
# Pass "cold" is the first after the PC was started, 1, 2 and 3 are the warm ones. Leave OBS closed: it takes the card too.
[CmdletBinding(DefaultParameterSetName = 'City')]
param(
    [Parameter(ParameterSetName = 'City', Mandatory)][ValidateSet('Stable25', 'Stable20', 'Quality', 'Performance', 'Smooth40', 'Smooth60')][string]$City,
    [Parameter(ParameterSetName = 'Installed', Mandatory)][switch]$Installed,
    [Parameter(ParameterSetName = 'City')][Parameter(ParameterSetName = 'Installed')][ValidateSet('cold', '1', '2', '3')][string]$Pass = '1',
    [Parameter(ParameterSetName = 'City')][Parameter(ParameterSetName = 'Installed')][string]$GameDirectory,
    [Parameter(ParameterSetName = 'City')][switch]$ForCompare,
    [Parameter(ParameterSetName = 'City')][switch]$DLSS5,
    [Parameter(ParameterSetName = 'City')][Parameter(ParameterSetName = 'Installed')][ValidateSet('pauses', 'passes', 'cpu')][string]$Find,
    [Parameter(ParameterSetName = 'Compare', Mandatory)][switch]$Compare,
    [Parameter(ParameterSetName = 'Compare')][ValidateRange(2, 6)][int]$Turns = 3,
    [Parameter(ParameterSetName = 'Report', Mandatory)][switch]$Report,
    [switch]$WhatIfOnly
)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $PSScriptRoot
$live = Join-Path $here 'logs\city-live.txt'
if ($Report) {
    $python = Join-Path (Split-Path -Parent $here) 'python\python.exe'
    if (-not (Test-Path -LiteralPath $python)) { $python = 'python' }
    & $python (Join-Path $here 'tools\city_report.py')
    exit $LASTEXITCODE
}
if ($Compare) {
    # What stands first is what the console has, or what costs more by its name. All of these change at once, without the
    # renderer made again, so both sides see the same street. The last value of each is put back by "default".
    $pairs = @(
        @('ray_tracing', 'on', 'off'), @('object_detail_distance', '1', '0.5'), @('small_cull_threshold', '1', '4'),
        @('grass_lod', '1', '0.5'), @('tessellation', 'high', 'low'), @('volumetrics_quality', 'high', 'low'),
        @('pom_quality', 'medium', 'low'), @('shadow_grass_shadows', 'medium', 'low'),
        @('bvh_quality', 'high', 'low'), @('alpha_transmission', 'high', 'low'),
        @('decal_quality', 'high', 'low'), @('particle_quality', 'medium', 'low'),
        @('layer_exact_barriers', 'off', 'on'), @('vehicle_lod_bias', '0', '1'),
        @('directional_screen_space_shadow_quality', '2', '0')
    )
    $at = 1
    $lines = @()
    foreach ($pair in $pairs) {
        for ($turn = 0; $turn -lt $Turns; $turn++) {
            foreach ($value in $pair[1], $pair[2]) { $lines += "+${at}s set $($pair[0]) $value"; $at += 3 }
        }
        $lines += "+${at}s set $($pair[0]) default"
        $at += 1
    }
    if ($WhatIfOnly) { $lines; return }
    if (-not (Test-Path -LiteralPath $live)) { throw 'No game waits for this: start one with -City Stable20 -ForCompare first.' }
    [IO.File]::AppendAllText($live, (($lines -join "`n") + "`n"))
    Write-Host "Stand still for $([Math]::Ceiling($at / 60)) minutes. Then quit the game and run: tools\city_report.py --options <its folder in logs\runs>"
    return
}
$with = if ($DLSS5) { '-DLSS5' } else { '' }
$start = @{ Label = "CITY-$(if ($Installed) { 'Installed' } else { $City })$with-$Pass"; Set = @() }
if ($Installed) { $start.CognacMode = 'clear' } else { $start.City = $City }
if ($DLSS5) { $start.DLSS5 = $true }
if ($ForCompare) {
    # No steps of the runtime's own and no cap: either would hide what an option costs.
    $start.Label = "CITY-$City$with-options"
    $start.Set = @('COGNAC_FIXED_QUALITY=1', 'COGNAC_FRAME_RATE=240', "COGNAC_INPUT_LIVE=$live")
}
if ($Find) {
    if ($ForCompare) { throw '-Find and -ForCompare are two different runs.' }
    $start.Label = "FIND-$(if ($Installed) { 'Installed' } else { $City })$with-$Find"
    $start.Set = switch ($Find) {
        'pauses' { @('COGNAC_HITCH_MS=110', 'COGNAC_HITCH_STACKS=12') }
        'passes' { @('COGNAC_CARD_TIMES=1') }
        'cpu' { @('COGNAC_CPU_SAMPLES_SHARE=100') }
    }
}
if ($GameDirectory) { $start.GameDirectory = $GameDirectory }
if ($WhatIfOnly) { $start; return }
if ($ForCompare) { [IO.File]::WriteAllText($live, '') }
& (Join-Path $PSScriptRoot 'launch.ps1') @start
exit $LASTEXITCODE
