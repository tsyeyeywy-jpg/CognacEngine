# Cognac Next: checks bin\launch.ps1 and tools\import-saves.ps1 without the game and without the runtime.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File package\tests\test-launch.ps1 [-Work <empty folder>]
#
# A copy of the package's scripts is put into a work folder (a temporary one unless -Work names it) with a DUMMY
# bin\Cognac.exe, a tiny program made here that writes its arguments and its COGNAC_*/LARP_* environment to a file
# and leaves, and a dummy "game" folder holding an empty game_scarlett_master.exe and a MicrosoftGame.config. The
# launch script is then started the way the Cognac launcher starts it, and what the dummy saw is compared with what
# each start must pass. Nothing outside the work folder is read or written; the real runtime is never started.
param([string]$Work = '')
$ErrorActionPreference = 'Stop'
$package = Split-Path -Parent $PSScriptRoot
if (-not $Work) { $Work = Join-Path ([IO.Path]::GetTempPath()) ("cognac-next-launch-test-" + [guid]::NewGuid().ToString('N')) }
if ((Test-Path -LiteralPath $Work) -and @(Get-ChildItem -LiteralPath $Work -Force).Count) { throw "-Work is not empty: $Work" }
$pkg = Join-Path $Work 'pkg'
$game = Join-Path $Work 'game'
New-Item -ItemType Directory -Force (Join-Path $pkg 'bin'), (Join-Path $pkg 'tools'), $game | Out-Null
Copy-Item -LiteralPath (Join-Path $package 'bin\launch.ps1') -Destination (Join-Path $pkg 'bin')
Copy-Item -LiteralPath (Join-Path $package 'tools\import-saves.ps1') -Destination (Join-Path $pkg 'tools')
Copy-Item -LiteralPath (Join-Path $package 'tools\presets') -Destination (Join-Path $pkg 'tools') -Recurse
foreach ($name in 'cognac-settings.json', 'cognac-runtime.json', 'cognac-features.json') { Copy-Item -LiteralPath (Join-Path $package $name) -Destination $pkg }
[IO.File]::WriteAllText((Join-Path $pkg 'BUILD.txt'), "Cognac Next - launch script test`r`n")
[IO.File]::WriteAllBytes((Join-Path $game 'game_scarlett_master.exe'), [byte[]]@())
[IO.File]::WriteAllText((Join-Path $game 'MicrosoftGame.config'), '<Game><TitleId>7952987A</TitleId></Game>')
# Placeholders for the components a switch asks for (empty files: the script only looks whether they are there).
foreach ($rel in 'D3D12\D3D12Core.dll', 'dlss\nvngx_dlssd.dll', 'dlss\nvngx_dlssnr.dll', 'shader-replace\placeholder.txt') {
    $path = Join-Path (Join-Path $pkg 'bin') $rel
    New-Item -ItemType Directory -Force (Split-Path -Parent $path) | Out-Null
    [IO.File]::WriteAllBytes($path, [byte[]]@())
}

# The dummy program.
Add-Type -OutputType ConsoleApplication -OutputAssembly (Join-Path $pkg 'bin\Cognac.exe') -TypeDefinition @'
using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
public static class Dummy {
    public static int Main(string[] args) {
        string here = Path.GetDirectoryName(System.Reflection.Assembly.GetExecutingAssembly().Location);
        var lines = new List<string>();
        foreach (string a in args) lines.Add("arg " + a);
        var names = new List<string>();
        foreach (DictionaryEntry e in Environment.GetEnvironmentVariables()) {
            string k = (string)e.Key;
            if (k.StartsWith("COGNAC_") || k.StartsWith("LARP_") || k.StartsWith("VICTORIA_") || k == "RUST_LOG" || k == "NO_COLOR") names.Add(k + "=" + (string)e.Value);
        }
        names.Sort(StringComparer.Ordinal);
        foreach (string n in names) lines.Add("env " + n);
        File.WriteAllLines(Path.Combine(here, "dummy-saw.txt"), lines.ToArray());
        string frames = Environment.GetEnvironmentVariable("COGNAC_FRAME_TIMES");
        if (!String.IsNullOrEmpty(frames)) File.WriteAllText(frames, "frame,t_us,interval_us\n1,0,\n");
        Console.Out.WriteLine("dummy Cognac.exe: " + string.Join(" ", args));
        if (args.Length > 0 && args[0] == "prepare-shaders") Console.Out.WriteLine("prepared     10/10 shaders (4 cached, 6 newly translated, 0 pipelines, 0 skipped)");
        Console.Error.WriteLine("dummy stderr line");
        return 0;
    }
}
'@

$shell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$script = Join-Path $pkg 'bin\launch.ps1'
$saw = Join-Path $pkg 'bin\dummy-saw.txt'
$settingsIni = Join-Path $pkg 'data\7952987A\settings.ini'
$failed = New-Object System.Collections.Generic.List[string]
$passed = 0
function Check([string]$what, [bool]$ok) {
    if ($ok) { $script:passed++ } else { $script:failed.Add($what); Write-Host "  FAILED: $what" }
}
function Set-Settings([hashtable]$change) {
    $cfg = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $package 'cognac-settings.json') | ConvertFrom-Json
    foreach ($key in $change.Keys) {
        if ($cfg.PSObject.Properties.Name -contains $key) { $cfg.$key = $change[$key] } else { $cfg | Add-Member -NotePropertyName $key -NotePropertyValue $change[$key] }
    }
    [IO.File]::WriteAllText((Join-Path $pkg 'cognac-settings.json'), ($cfg | ConvertTo-Json), (New-Object Text.UTF8Encoding($false)))
}
# One start, the way the launcher makes it; returns the output lines and the exit code.
function Start-Launch([string[]]$more) {
    if (Test-Path -LiteralPath $saw) { Remove-Item -LiteralPath $saw }
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $script, '-GameDirectory', $game, '-CognacMode', 'clear', '-Launcher') + $more
    $ErrorActionPreference = 'Continue'
    $output = & $shell @arguments 2>&1 | ForEach-Object { "$_" }
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    $seen = @()
    if (Test-Path -LiteralPath $saw) { $seen = @(Get-Content -LiteralPath $saw) }
    return @{ out = @($output); code = $code; saw = $seen; args = @($seen | Where-Object { $_ -like 'arg *' } | ForEach-Object { $_.Substring(4) }); env = @($seen | Where-Object { $_ -like 'env *' } | ForEach-Object { $_.Substring(4) }) }
}
# The whole output as one line: the host wraps a warning or an error at the window's width.
function Flat([object[]]$lines) { return (($lines -join ' ') -replace '\s+', ' ') }
function Ini() { if (Test-Path -LiteralPath $settingsIni) { return @(Get-Content -LiteralPath $settingsIni) } return @() }
# The value a key ends with in settings.ini (the last line of a key wins in the runtime).
function Last([string]$key) { $hit = @(Ini | Where-Object { $_ -match "^\s*$key\s*=" }) | Select-Object -Last 1; if ($hit) { return ($hit -split '=', 2)[1].Trim() } return $null }

Write-Host "1. the default settings: the owner's picture, everything experimental off"
$r = Start-Launch @('-Label', 't1', '-SeriesS')
Check 'default start: exit 0' ($r.code -eq 0)
Check 'default start: the dummy was started as run <title> --execute --console series-s -- -skipToIIS' (($r.args -join '|') -eq ('run|' + (Join-Path $game 'game_scarlett_master.exe') + '|--execute|--console|series-s|--|-skipToIIS'))
foreach ($want in "COGNAC_CACHE_DIR=$(Join-Path $pkg 'cache')", "COGNAC_DATA_DIR=$(Join-Path $pkg 'data')", "COGNAC_DLSS_PATH=$(Join-Path $pkg 'bin\dlss')", 'COGNAC_RESOLUTION=2560x1440', 'COGNAC_UPSCALER=dlss', 'COGNAC_UPSCALER_SCALE=0.667', 'COGNAC_DLSS_PRESET=K', 'COGNAC_SHARPENING=1', 'COGNAC_ANISOTROPY=16x', 'COGNAC_FRAME_GENERATION=off', 'COGNAC_TEXTURE_DETAIL=0', 'COGNAC_DISPLAY_MODE=borderless', 'COGNAC_FRAME_RATE=120', 'COGNAC_WARM_MANIFEST=1', 'COGNAC_CONTROLS=mnk', 'NO_COLOR=1') {
    Check "default start: $want" ($r.env -contains $want)
}
foreach ($never in 'COGNAC_FRAME_WARP=', 'COGNAC_NEURAL_RENDERING=', 'COGNAC_RR=', 'COGNAC_SAFE_MODE=', 'COGNAC_SUBRENDER_WORKERS=', 'COGNAC_FRAME_GENERATOR=', 'COGNAC_MFG_UNLOCKER=', 'COGNAC_PRELOAD=', 'COGNAC_CITY_FPS=', 'COGNAC_MIP_BIAS=', 'LARP_', 'VICTORIA_') {
    Check "default start: no $never" (-not @($r.env | Where-Object { $_.StartsWith($never) }).Count)
}
Check 'default start: settings.ini holds the Metro preset in VODKA key names' ((Last 'lod_scale') -eq '0.75' -and (Last 'tex_lod_scale_buildings') -eq '1.5' -and (Last 'vehicle_max_texture_quality') -eq 'ultra')
Check 'default start: no Cognac-only key name in settings.ini' (-not @(Ini | Where-Object { $_ -match '^\s*(object_detail_distance|texture_distance_|vehicle_texture_limit|decoration_texture_shift)' }).Count)
Check 'default start: frame_warp, neural_rendering, ray_reconstruction off in settings.ini' ((Last 'frame_warp') -eq 'off' -and (Last 'neural_rendering') -eq 'off' -and (Last 'ray_reconstruction') -eq 'off')
Check 'default start: async_compute_enabled stays off' ((Last 'async_compute_enabled') -eq 'off')
Check 'default start: 16x anisotropic filtering, and no line for an option the settings do not hold' (($r.env -contains 'COGNAC_ANISOTROPY=16x') -and $null -eq (Last 'anisotropy_all') -and $null -eq (Last 'texture_pace'))
Check 'default start: @leonida lines for the launcher' ((@($r.out | Where-Object { $_ -like '@leonida log=*play.log' }).Count -eq 1) -and (@($r.out | Where-Object { $_ -match '^@leonida stage=run pid=\d+$' }).Count -eq 1))
Check 'default start: the async compute line says off' (@($r.out | Where-Object { $_ -like 'async compute: off*' }).Count -eq 1)
$playLog = Get-Content -Raw -LiteralPath (Join-Path $pkg 'logs\play.log')
Check 'default start: play.log has the program''s standard output and its standard error' ($playLog -match 'dummy Cognac\.exe: run' -and $playLog -match 'dummy stderr line')
$runTxt = @(Get-ChildItem -LiteralPath (Join-Path $pkg 'logs\runs') -Recurse -Filter run.txt)
Check 'default start: logs\runs\<time>_t1\run.txt' ($runTxt.Count -eq 1 -and (Get-Content -Raw -LiteralPath $runTxt[0].FullName) -match 'label    t1')
$kept = if ($runTxt.Count) { $runTxt[0].DirectoryName } else { $pkg }
Check 'default start: COGNAC_FRAME_TIMES is logs\frames.csv, as in the stable package' ($r.env -contains "COGNAC_FRAME_TIMES=$(Join-Path $pkg 'logs\frames.csv')")
Check 'default start: the session folder keeps frames.csv, play.log, settings.ini and cognac-settings.json' (-not @('frames.csv', 'play.log', 'settings.ini', 'cognac-settings.json' | Where-Object { -not (Test-Path -LiteralPath (Join-Path $kept $_) -PathType Leaf) }).Count)
Check 'default start: cache and data are marked as this runtime''s' ((Test-Path -LiteralPath (Join-Path $pkg 'cache\.cognac-next')) -and (Test-Path -LiteralPath (Join-Path $pkg 'data\.cognac-next')))

Write-Host "2. every switch on in cognac-settings.json"
Set-Settings @{ frame_warp = '1'; frame_warp_deg = '2.5'; neural = '1'; nr_scale = '50'; rr = '1'; fg = '2x'; fg_gen = 'dlss'; weather_fix = '1'; rain_fix = '1'; async_compute = '1'; reflex = 'on'; anisotropy_all = 'on'; texture_pace = 'on' }
$r = Start-Launch @('-Label', 't2', '-SeriesS')
Check 'switches on: exit 0' ($r.code -eq 0)
Check 'switches on: settings.ini frame_warp, neural_rendering, ray_reconstruction, rain_fix on, scale 50%' ((Last 'frame_warp') -eq 'on' -and (Last 'neural_rendering') -eq 'on' -and (Last 'neural_rendering_scale') -eq '50%' -and (Last 'ray_reconstruction') -eq 'on' -and (Last 'rain_fix') -eq 'on')
Check 'switches on: async_compute_enabled = on wins over the preset''s off' ((Last 'async_compute_enabled') -eq 'on' -and @(Ini | Where-Object { $_ -match '^\s*async_compute_enabled\s*=\s*off' }).Count -eq 1)
foreach ($want in 'COGNAC_SUBRENDER_WORKERS=5', 'COGNAC_ASYNC_COMPUTE=1', 'COGNAC_FRAME_GENERATION=2x', 'COGNAC_FRAME_GENERATOR=dlss', 'COGNAC_FRAME_WARP_MAX_DEG=2.5', 'COGNAC_WEATHER_FIX=1', 'COGNAC_REFLEX=on') {
    Check "switches on: $want" ($r.env -contains $want)
}
foreach ($never in 'COGNAC_FRAME_WARP=', 'COGNAC_NEURAL_RENDERING=', 'COGNAC_NEURAL_RENDERING_SCALE=', 'COGNAC_RR=', 'COGNAC_RAIN_FIX=', 'COGNAC_SAFE_MODE=') {
    Check "switches on: $never is written to settings.ini, not passed" (-not @($r.env | Where-Object { $_.StartsWith($never) }).Count)
}
Check 'switches on: anisotropy_all and texture_pace are lines of settings.ini, no variables' ((Last 'anisotropy_all') -eq 'on' -and (Last 'texture_pace') -eq 'on' -and -not @($r.env | Where-Object { $_ -match '^(COGNAC_(ANISOTROPY_ALL|TEXTURE_PACE))?=' }).Count)
Check 'switches on: the async compute line says ON, 5 threads' (@($r.out | Where-Object { $_ -like 'async compute: ON: 5 recording threads*' }).Count -eq 1)
# NVIDIA's files are no part of the package: one that a switch needs and that is not in place is said (and only that one).
Check 'switches on: Frame Warp without bin\dlss\nvngx_latewarp.dll is said' ((Flat $r.out) -match 'frame_warp is on, but bin\\dlss\\nvngx_latewarp\.dll \(NVIDIA Reflex 2\) is not there')
Check 'switches on: Neural Rendering with its file in place is not warned of' ((Flat $r.out) -notmatch 'neural is on, but neither')
[IO.File]::WriteAllBytes((Join-Path $pkg 'bin\dlss\nvngx_latewarp.dll'), [byte[]]@())
$r = Start-Launch @('-Label', 't2b', '-SeriesS')
Check 'switches on: with nvngx_latewarp.dll in bin\dlss nothing is warned of' ($r.code -eq 0 -and (Flat $r.out) -notmatch 'is not there')

Write-Host "3. the same settings with -SafeMode"
$r = Start-Launch @('-Label', 't3', '-SeriesS', '-SafeMode')
Check 'safe start: exit 0' ($r.code -eq 0)
Check 'safe start: COGNAC_SAFE_MODE=1' ($r.env -contains 'COGNAC_SAFE_MODE=1')
Check 'safe start: Frame Warp and Neural Rendering off in settings.ini' ((Last 'frame_warp') -eq 'off' -and (Last 'neural_rendering') -eq 'off')
Check 'safe start: asynchronous compute left out' ((Last 'async_compute_enabled') -eq 'off' -and -not @($r.env | Where-Object { $_ -match '^COGNAC_(SUBRENDER_WORKERS|ASYNC_COMPUTE|FRAME_WARP_MAX_DEG|FRAME_WARP|NEURAL_RENDERING)=' }).Count)
Check 'safe start: what is not experimental stays (frame generation, Ray Reconstruction)' (($r.env -contains 'COGNAC_FRAME_GENERATION=2x') -and (Last 'ray_reconstruction') -eq 'on')
Check 'safe start: the two option lines stay, they are not experimental' ((Last 'anisotropy_all') -eq 'on' -and (Last 'texture_pace') -eq 'on')

Write-Host "4. a safe start as an older launcher asks for it (-Set COGNAC_SAFE_MODE=1 and the experimental names emptied)"
$r = Start-Launch @('-Label', 't4', '-SeriesS', '-Set', 'COGNAC_SAFE_MODE=1,COGNAC_FRAME_WARP=,COGNAC_FRAME_WARP_MAX_DEG=,COGNAC_NEURAL_RENDERING=')
Check 'safe by -Set: exit 0 and COGNAC_SAFE_MODE=1' ($r.code -eq 0 -and $r.env -contains 'COGNAC_SAFE_MODE=1')
Check 'safe by -Set: Frame Warp, Neural Rendering and asynchronous compute off' ((Last 'frame_warp') -eq 'off' -and (Last 'neural_rendering') -eq 'off' -and (Last 'async_compute_enabled') -eq 'off' -and -not @($r.env | Where-Object { $_ -match '^COGNAC_(SUBRENDER_WORKERS|ASYNC_COMPUTE)=' }).Count)

Write-Host "5. asynchronous compute with a thread count set by hand"
$r = Start-Launch @('-Label', 't5', '-SeriesS', '-Set', 'COGNAC_SUBRENDER_WORKERS=8')
Check 'threads by hand: the count asked for is kept' ($r.code -eq 0 -and $r.env -contains 'COGNAC_SUBRENDER_WORKERS=8')
Check 'threads by hand: the title''s switch is not turned on, and that is said' ((Last 'async_compute_enabled') -eq 'off' -and (Flat $r.out) -match 'COGNAC_SUBRENDER_WORKERS=8 was set by hand' -and @($r.out | Where-Object { $_ -like 'async compute: asked, but OFF*' }).Count -eq 1)

Write-Host "6. -WarmCache runs the runtime's own preparation and never the title"
$r = Start-Launch @('-Label', 't6', '-SeriesS', '-WarmCache')
Check 'prepare: exit 0' ($r.code -eq 0)
Check 'prepare: prepare-shaders <game folder> --prepare-mode full' (($r.args -join '|') -eq ('prepare-shaders|' + $game + '|--prepare-mode|full'))
Check 'prepare: @leonida stage=pipelines and verdict=prepared' ((@($r.out | Where-Object { $_ -eq '@leonida stage=pipelines' }).Count -eq 1) -and (@($r.out | Where-Object { $_ -eq '@leonida stage=end verdict=prepared' }).Count -eq 1))
Check 'prepare: no run of the title' (-not ($r.args -contains '--execute'))
$runDir = @(Get-ChildItem -LiteralPath (Join-Path $pkg 'logs\runs') -Directory -Filter '*_t6') | Select-Object -Last 1
Check 'prepare: no frame times asked for and none kept' (-not @($r.env | Where-Object { $_.StartsWith('COGNAC_FRAME_TIMES=') }).Count -and $runDir -and -not (Test-Path -LiteralPath (Join-Path $runDir.FullName 'frames.csv')))

Write-Host "7. a setting that is not one of its values stops the start"
Set-Settings @{ frame_warp = 'yes' }
$r = Start-Launch @('-Label', 't7', '-SeriesS')
Check 'bad value: the start stops before the program' ($r.code -ne 0 -and -not $r.saw.Count -and (Flat $r.out) -match 'Invalid Cognac setting: frame_warp')
Set-Settings @{ anisotropy_all = '1' }
$r = Start-Launch @('-Label', 't7b', '-SeriesS')
Check 'bad option line: the start stops before the program' ($r.code -ne 0 -and -not $r.saw.Count -and (Flat $r.out) -match 'Invalid Cognac setting: anisotropy_all')
# The value off is written as well (your choice before the profile's); your own user-settings.ini still comes last.
Set-Settings @{ anisotropy_all = 'off'; texture_pace = 'on' }
[IO.File]::WriteAllText((Join-Path $pkg 'user-settings.ini'), "texture_pace = off`r`n")
$r = Start-Launch @('-Label', 't7c', '-SeriesS')
Check 'option lines: off is written too, and user-settings.ini wins' ($r.code -eq 0 -and (Last 'anisotropy_all') -eq 'off' -and (Last 'texture_pace') -eq 'off' -and @(Ini | Where-Object { $_ -ceq 'texture_pace = on' }).Count -eq 1)
Remove-Item -LiteralPath (Join-Path $pkg 'user-settings.ini')
# The strengths of RCAS the launcher offers from this script's own table, beside the older ones.
Set-Settings @{ sharp = '0.8' }
$r = Start-Launch @('-Label', 't7s', '-SeriesS')
Check 'sharpness: 0.8 is passed as it is' ($r.code -eq 0 -and $r.env -contains 'COGNAC_SHARPENING=0.8')
Set-Settings @{ anisotropy_all = 'off'; texture_pace = 'on' }
# A runtime that does not declare the features gets neither line, and is said so.
$features = [IO.File]::ReadAllText((Join-Path $pkg 'cognac-features.json'))
[IO.File]::WriteAllText((Join-Path $pkg 'cognac-features.json'), ($features -replace ',\s*"anisotropy-all",\s*"texture-pace"', ''))
$r = Start-Launch @('-Label', 't7d', '-SeriesS')
Check 'option lines: not declared, not written, and said for the one that is on' ($r.code -eq 0 -and $null -eq (Last 'anisotropy_all') -and $null -eq (Last 'texture_pace') -and (Flat $r.out) -match 'texture_pace=on needs a runtime that declares texture-pace' -and (Flat $r.out) -notmatch 'anisotropy_all=')
[IO.File]::WriteAllText((Join-Path $pkg 'cognac-features.json'), $features)
Set-Settings @{}

Write-Host "8. a cache folder another runtime made is refused"
Remove-Item -LiteralPath (Join-Path $pkg 'cache') -Recurse -Force
New-Item -ItemType Directory -Force (Join-Path $pkg 'cache\pipelines') | Out-Null
[IO.File]::WriteAllText((Join-Path $pkg 'cache\pipelines\created-pipelines.bin'), 'another runtime')
$r = Start-Launch @('-Label', 't8', '-SeriesS')
Check 'foreign cache: refused, the program is not started' ($r.code -ne 0 -and -not $r.saw.Count -and (Flat $r.out) -match 'was not made by this runtime')
Check 'foreign cache: left as it was' ((Get-Content -Raw -LiteralPath (Join-Path $pkg 'cache\pipelines\created-pipelines.bin')) -eq 'another runtime')
Remove-Item -LiteralPath (Join-Path $pkg 'cache') -Recurse -Force

Write-Host "9. tools\import-saves.ps1 takes a copy and leaves the source as it is"
$other = Join-Path $Work 'other-install'
$save = Join-Path $other 'data\7952987A\saves\0009000000000001\container~1\v3'
New-Item -ItemType Directory -Force $save, (Join-Path $other 'logs') | Out-Null
[IO.File]::WriteAllBytes((Join-Path $save '0'), [byte[]](1..200))
[IO.File]::WriteAllText((Join-Path $save 'manifest'), 'a save')
$before = @(Get-ChildItem -LiteralPath $other -Recurse -File | ForEach-Object { $_.FullName + ' ' + (Get-FileHash -LiteralPath $_.FullName).Hash + ' ' + $_.LastWriteTimeUtc.Ticks })
Remove-Item -LiteralPath (Join-Path $pkg 'data') -Recurse -Force
$ErrorActionPreference = 'Continue'
$out = & $shell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $pkg 'tools\import-saves.ps1') -From $other 2>&1 | ForEach-Object { "$_" }
$code = $LASTEXITCODE
$ErrorActionPreference = 'Stop'
$after = @(Get-ChildItem -LiteralPath $other -Recurse -File | ForEach-Object { $_.FullName + ' ' + (Get-FileHash -LiteralPath $_.FullName).Hash + ' ' + $_.LastWriteTimeUtc.Ticks })
$copy = Join-Path $pkg 'data\7952987A\saves\0009000000000001\container~1\v3'
Check 'import: exit 0' ($code -eq 0)
Check 'import: the save is copied byte for byte' ((Test-Path -LiteralPath (Join-Path $copy '0')) -and (Get-FileHash -LiteralPath (Join-Path $copy '0')).Hash -eq (Get-FileHash -LiteralPath (Join-Path $save '0')).Hash -and (Get-Content -Raw -LiteralPath (Join-Path $copy 'manifest')) -eq 'a save')
Check 'import: the source is unchanged (names, bytes, times)' (($before -join "`n") -eq ($after -join "`n"))
Check 'import: the data folder is marked as this runtime''s' (Test-Path -LiteralPath (Join-Path $pkg 'data\.cognac-next'))
$ErrorActionPreference = 'Continue'
$out = & $shell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $pkg 'tools\import-saves.ps1') -From $other 2>&1 | ForEach-Object { "$_" }
$code = $LASTEXITCODE
$ErrorActionPreference = 'Stop'
Check 'import: a second time without -Force is refused' ($code -ne 0 -and (Flat $out) -match 'holds saves already')
$r = Start-Launch @('-Label', 't9', '-SeriesS')
Check 'import: the next start takes the data folder with the copied saves' ($r.code -eq 0 -and (Test-Path -LiteralPath (Join-Path $copy '0')))

Write-Host ""
Write-Host "launch script test: $passed passed, $($failed.Count) failed (work folder $Work)"
if ($failed.Count) { $failed | ForEach-Object { Write-Host "  failed: $_" }; exit 1 }
exit 0
