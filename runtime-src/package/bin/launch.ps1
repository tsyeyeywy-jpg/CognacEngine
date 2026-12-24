# Cognac City launch entry point. The launcher supplies -GameDirectory.
# The game's folder is read from game-dir.txt (configure.cmd writes it), the frame-rate cap and the
# stream budget from options.ini, both in the package's folder, at each launch. The shader cache, the
# game's saves and settings, and the log stay there too: cache\, data\, logs\play.log (written anew at
# each launch; that of the launch before is logs\play.log.last).
# -Set NAME=VALUE[,NAME=VALUE...]: switches for this start only, set after user.env and user.ps1 (so they win),
# never written anywhere: an A/B of one switch without changing user.env. -Label NAME: when the game ends,
# logs\play.log and logs\frames.csv are copied to logs\runs\<start time>_<NAME>\ with run.txt (the exe's SHA-256,
# the switches set here, start and end), so the next start does not overwrite them. Without one the name is "play".
# -SafeMode: a safe start. The experimental features (the rows marked experimental in the table below: Frame Warp,
# Neural Rendering, the title's async compute, streamed textures made early, the new picture rows, the third-party
# MFG-Unlocker, which is told 0 in words: the runtime takes one it finds under bin\mfg by itself) are off for this
# start only, whatever cognac-settings.json, user.env, user.ps1 or -Set say, the profile metro-plus is metro, and
# COGNAC_SAFE_MODE=1 is set; nothing is written.
# -ProfileOnce NAME: with -CognacMode, another profile of cognac-settings.json for this start only; the file stays.
# (metro-plus sharpens with RCAS: a sharpness of 0.4, made for NIS, is 1 for that start; another profile in the
# place of metro-plus leaves its rows out.)
param(
    [switch]$Intro, [switch]$SeriesS, [switch]$CardTimes,
    [string[]]$Set = @(), [string]$Label = '',
    [ValidateSet('clear', 'fast', 'stages')][string]$CognacMode,
    [string]$GameDirectory, [switch]$WarmCache, [switch]$Launcher, [switch]$SafeMode,
    [string]$ProfileOnce = ''
)
$ErrorActionPreference = 'Stop'
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin

# Files of the package's former name (VictoriaEngine) take the new one once, with what they hold.
foreach ($pair in @(@('victoria-settings.json', 'cognac-settings.json'), @('victoria-runtime.json', 'cognac-runtime.json'))) {
    $former = Join-Path $here $pair[0]
    $now = Join-Path $here $pair[1]
    if ((Test-Path -LiteralPath $former -PathType Leaf) -and -not (Test-Path -LiteralPath $now)) {
        # UTF-8 without a BOM: the launcher reads these files as plain UTF-8 JSON.
        $moved = (Get-Content -Raw -Encoding UTF8 -LiteralPath $former) -replace 'VictoriaEngine', 'Cognac'
        [IO.File]::WriteAllText($now, $moved, (New-Object Text.UTF8Encoding($false)))
        # One put back from a backup finds an .old there already: no reason not to start.
        $old = if (Test-Path -LiteralPath "$former.old") { '.old-' + (Get-Date -Format 'yyyyMMdd-HHmmss') } else { '.old' }
        Rename-Item -LiteralPath $former -NewName ($pair[0] + $old)
    }
}
# A switch of the former name (VICTORIA_*), from user.env, user.ps1 or -Set, is read as COGNAC_*.
function ConvertTo-CognacName([string]$name) { $name -replace '^(LARP|VICTORIA)_', 'COGNAC_' }

if ($GameDirectory) {
    $gameDir = $GameDirectory
} else {
    $gameFile = Join-Path $here 'game-dir.txt'
    if (-not (Test-Path -LiteralPath $gameFile -PathType Leaf)) { throw 'no game-dir.txt: run configure.cmd first' }
    $gameDir = (Get-Content -LiteralPath $gameFile -TotalCount 1).Trim()
}
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path $title)) { throw "no game at ${title}: run configure.cmd again" }

# options.ini: `key = value` lines, `;` starts a comment. A key left out keeps the value below.
$ini = Join-Path $here 'options.ini'
$opt = @{ frame_rate = '60'; stream_budget = 'default' }
if (Test-Path $ini) {
    foreach ($line in Get-Content $ini) {
        $t = ($line -replace '[;#].*$', '').Trim()
        if (-not $t) { continue }
        $k, $v = $t -split '=', 2 | ForEach-Object { $_.Trim().ToLowerInvariant() }
        # A key this version does not know (left from an older package, as wave_lanes) is skipped, not fatal.
        if ($null -eq $v -or -not $opt.ContainsKey($k)) { Write-Warning "${ini}: skipped, not an option of this version: $line"; continue }
        $opt[$k] = $v
    }
}
if ($opt['frame_rate'] -notin '30', '40', '60') {
    throw "${ini}: frame_rate is 30, 40 or 60, not $($opt['frame_rate'])"
}
if ($opt['stream_budget'] -notmatch '^(default|[1-9][0-9]{0,6})$') {
    throw "${ini}: stream_budget is default or a number of MB (as 2000), not $($opt['stream_budget'])"
}

# Only these switches: none taken over from the shell this is started in.
Get-ChildItem env: | Where-Object { $_.Name -match '^(COGNAC|VICTORIA|LARP)_' } | ForEach-Object { Remove-Item "env:$($_.Name)" }
$env:COGNAC_CACHE_DIR = Join-Path $here 'cache'
$env:COGNAC_KEEP_DRAWN_PIPELINES = '1'
$env:COGNAC_KEEP_DRAWN_SIBLINGS = '1'
$env:COGNAC_KEEP_WORLD_LOAD = '1'
$env:COGNAC_WARM_MANIFEST = '1'
$env:COGNAC_DATA_DIR = Join-Path $here 'data'
$env:COGNAC_FRAME_RATE = $opt['frame_rate']
$env:COGNAC_DLSS_PATH = Join-Path $bin 'dlss'
$env:COGNAC_FSR_PATH = Join-Path $bin 'fsr'
$env:COGNAC_DS_TRIGGERS = '1'
$env:COGNAC_PROMPTS = 'auto'
$env:COGNAC_CITY_NATIVE_MATH = '1'
# Optional: uncomment to enable MFGUnlocker (DLSS FG on RTX 30-series) or HDR10 output:
# $env:COGNAC_MFG_UNLOCKER = '1'
# $env:COGNAC_HDR = '1'

# The optional switches of cognac-settings.json: settings key -> variable, or -> line of the title's options file.
# The table is made from the launcher's launcher/cognac/backend/features.py (its one source: change a name there,
# then paste what it prints here). Every key is OPTIONAL: a settings file without it starts exactly as before, with
# the feature off. A value is checked strictly against `values`. A row that `needs` a feature, or a value named in
# `valueNeeds`, is passed only when this runtime declares that feature in cognac-features.json beside
# cognac-runtime.json ({"format": 1, "features": [...]}; a missing or broken file declares none).
#   kind    flag: the variable `env` = 1 when the key is 1 (its `lines`, if any, are appended then too);
#           choice: `env` = the value; line: `option = value` appended to the copy of the profile's options file,
#           only when the key is in the settings file; lines: the fixed `lines` appended when the key is 1
#           (under [`section`])
#   with    passed only while that other key is on        files   one of these under bin\ must be there
#   emit    on = only when not the default, always = each start
#   profiles  the value under that profile when the settings file does not hold the key
#   soft    NAME=value a flag also sets when on, unless you set NAME yourself (user.env, user.ps1, -Set): then
#           yours stays, with a warning
# >>> cognac-features (generated: python -I launcher\cognac\backend\features.py; do not edit by hand)
$featureRows = @(
    @{ key = 'detail'; kind = 'flag'; env = 'COGNAC_CITY_DETAIL'; option = ''; lines = ''; section = 'picture'; values = '0|1'; default = '0'; emit = 'on'; needs = ''; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '0' }
    @{ key = 'upscaler_sharpener'; kind = 'line'; env = ''; option = 'upscaler_sharpener'; lines = ''; section = 'picture'; values = 'nis|rcas'; default = 'nis'; emit = 'on'; needs = 'sharpener-rcas'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '0' }
    @{ key = 'dlss_reactive_mask'; kind = 'line'; env = ''; option = 'dlss_reactive_mask'; lines = ''; section = 'picture'; values = 'off|on'; default = 'off'; emit = 'on'; needs = 'dlss-reactive-mask'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '1' }
    @{ key = 'anisotropy_all'; kind = 'line'; env = ''; option = 'anisotropy_all'; lines = ''; section = 'picture'; values = 'off|on'; default = 'off'; emit = 'on'; needs = 'anisotropy-all'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '1' }
    @{ key = 'texture_detail'; kind = 'choice'; env = 'COGNAC_TEXTURE_DETAIL'; option = ''; lines = ''; section = 'picture'; values = '0|1|2'; default = '0'; emit = 'always'; needs = ''; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '0' }
    @{ key = 'texture_pace'; kind = 'line'; env = ''; option = 'texture_pace'; lines = ''; section = 'picture'; values = 'off|on'; default = 'off'; emit = 'on'; needs = 'texture-pace'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '1' }
    @{ key = 'native_math'; kind = 'choice'; env = 'COGNAC_CITY_NATIVE_MATH'; option = ''; lines = ''; section = 'picture'; values = '1|0'; default = '1'; emit = 'on'; needs = ''; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '0' }
    @{ key = 'shadow_blocks_fix'; kind = 'lines'; env = ''; option = ''; lines = 'directional_screen_space_shadow_quality = 0|rt_directional_shadows = low|shadow_soft_shadows = low'; section = 'untested'; values = '0|1'; default = '0'; emit = 'on'; needs = ''; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '0' }
    @{ key = 'fast_shaders'; kind = 'flag'; env = 'COGNAC_FAST_SHADERS'; option = ''; lines = ''; section = 'picture'; values = '0|1'; default = '0'; emit = 'on'; needs = 'fast-shaders'; valueNeeds = ''; with = ''; files = ''; profiles = 'metro-plus=1'; soft = ''; experimental = '1' }
    @{ key = 'reflex'; kind = 'choice'; env = 'COGNAC_REFLEX'; option = ''; lines = ''; section = 'picture'; values = 'preset|off|on|boost'; default = 'preset'; emit = 'on'; needs = 'reflex'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '0' }
    @{ key = 'fg'; kind = 'choice'; env = 'COGNAC_FRAME_GENERATION'; option = ''; lines = ''; section = 'picture'; values = 'off|2x|3x|4x|5x|6x'; default = 'off'; emit = 'always'; needs = ''; valueNeeds = '3x=fg-3x|4x=fg-4x|5x=fg-5x|6x=fg-6x'; with = ''; files = ''; profiles = ''; soft = ''; experimental = '0' }
    @{ key = 'fg_gen'; kind = 'choice'; env = 'COGNAC_FRAME_GENERATOR'; option = ''; lines = ''; section = 'picture'; values = 'auto|fsr|dlss|mvfg'; default = 'auto'; emit = 'always'; needs = ''; valueNeeds = 'dlss=fg-dlss|mvfg=fg-mvfg'; with = 'fg'; files = ''; profiles = ''; soft = ''; experimental = '0' }
    @{ key = 'mfg_unlocker'; kind = 'flag'; env = 'COGNAC_MFG_UNLOCKER'; option = ''; lines = ''; section = 'picture'; values = '0|1'; default = '0'; emit = 'on'; needs = 'mfg-unlocker'; valueNeeds = ''; with = ''; files = 'mfg\MFGUnlocker.dll'; profiles = ''; soft = ''; experimental = '1' }
    @{ key = 'pipeline_prewarm'; kind = 'line'; env = ''; option = 'pipeline_prewarm'; lines = ''; section = 'picture'; values = 'off|512|1024|2048'; default = 'off'; emit = 'on'; needs = 'pipeline-prewarm'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '1' }
    @{ key = 'frame_warp'; kind = 'flag'; env = 'COGNAC_FRAME_WARP'; option = ''; lines = ''; section = 'picture'; values = '0|1'; default = '0'; emit = 'on'; needs = 'frame-warp'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '1' }
    @{ key = 'frame_warp_deg'; kind = 'choice'; env = 'COGNAC_FRAME_WARP_MAX_DEG'; option = ''; lines = ''; section = 'picture'; values = '1.0|1.1|1.2|1.3|1.4|1.5|1.6|1.7|1.8|1.9|2.0|2.1|2.2|2.3|2.4|2.5|2.6|2.7|2.8|2.9|3.0|3.1|3.2|3.3|3.4|3.5|3.6|3.7|3.8|3.9|4.0'; default = '1.9'; emit = 'always'; needs = 'frame-warp'; valueNeeds = ''; with = 'frame_warp'; files = ''; profiles = ''; soft = ''; experimental = '1' }
    @{ key = 'neural'; kind = 'flag'; env = 'COGNAC_NEURAL_RENDERING'; option = ''; lines = ''; section = 'picture'; values = '0|1'; default = '0'; emit = 'on'; needs = 'neural-rendering'; valueNeeds = ''; with = ''; files = 'dlss\nvngx_dlssnr.dll|dlss-nr-compat\nvngx_dlssnr.dll'; profiles = ''; soft = ''; experimental = '1' }
    @{ key = 'async_compute'; kind = 'flag'; env = 'COGNAC_ASYNC_COMPUTE'; option = ''; lines = 'async_compute_enabled = on'; section = 'untested'; values = '0|1'; default = '0'; emit = 'on'; needs = 'async-compute'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = 'COGNAC_SUBRENDER_WORKERS=5'; experimental = '1' }
    @{ key = 'layer_mips_off_thread'; kind = 'line'; env = ''; option = 'layer_mips_off_thread'; lines = ''; section = 'picture'; values = 'off|on'; default = 'off'; emit = 'on'; needs = 'mips-off-thread'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '1' }
    @{ key = 'weather_fix'; kind = 'flag'; env = 'COGNAC_WEATHER_FIX'; option = ''; lines = ''; section = 'picture'; values = '0|1'; default = '0'; emit = 'on'; needs = 'weather-fix|rain-fix'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '0' }
    @{ key = 'game_clock'; kind = 'line'; env = ''; option = 'game_clock'; lines = ''; section = 'picture'; values = 'off|on'; default = 'off'; emit = 'on'; needs = 'game-clock'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '0' }
    @{ key = 'weather'; kind = 'line'; env = ''; option = 'weather'; lines = ''; section = 'picture'; values = 'default|clear|rain|thunder|fog|overcast'; default = 'default'; emit = 'on'; needs = 'weather'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '1' }
    @{ key = 'time'; kind = 'line'; env = ''; option = 'time_of_day'; lines = ''; section = 'picture'; values = 'default|morning|day|evening|night|cycle'; default = 'default'; emit = 'on'; needs = 'time-of-day'; valueNeeds = ''; with = ''; files = ''; profiles = ''; soft = ''; experimental = '1' }
)
# <<< cognac-features
$declared = @()
$featuresFile = Join-Path $here 'cognac-features.json'
if (Test-Path -LiteralPath $featuresFile -PathType Leaf) {
    try {
        $featureList = Get-Content -Raw -Encoding UTF8 -LiteralPath $featuresFile | ConvertFrom-Json
        if ($featureList.format -eq 1 -and $featureList.features) {
            $declared = @($featureList.features | Where-Object { $_ -is [string] })
        }
    } catch {
        Write-Warning "cognac-features.json: $($_.Exception.Message) No optional feature is passed."
    }
}

$logs = Join-Path $here 'logs'
New-Item -ItemType Directory -Force $env:COGNAC_CACHE_DIR, $env:COGNAC_DATA_DIR, $logs | Out-Null
# The launcher and the batch files share the same save, logs and cache directories.
$lockPath = Join-Path $logs 'runtime.lock'
try {
    $runtimeLock = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
} catch [IO.IOException] {
    throw "Cannot lock this Cognac installation. Close its running game or prewarm session ($lockPath)."
}
$log = Join-Path $logs $(if ($WarmCache) { 'prewarm.log' } else { 'play.log' })
$env:COGNAC_FRAME_TIMES = Join-Path $logs 'frames.csv'
Set-Location $here

try {
    # Your own settings: user.env and user.ps1 in the package's folder, beside options.ini. No zip carries them, so
    # an update never replaces them (it replaces this file: nothing of yours belongs in here). They are read after
    # the settings above and before the game starts, so what they set wins. A mistake in them is reported and the
    # game starts all the same.
    $userEnv = Join-Path $here 'user.env'
    if (Test-Path -LiteralPath $userEnv -PathType Leaf) {
        Write-Host "user.env: $userEnv"
        try {
            # NAME=value lines, taken as written (nothing in them is run); `#` or `;` starts a comment line.
            $userNew = @()
            foreach ($userLine in Get-Content -LiteralPath $userEnv) {
                $userText = $userLine.Trim()
                if (-not $userText -or $userText -match '^[#;]') { continue }
                if ($userText -notmatch '^([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$') {
                    Write-Warning "user.env: skipped, not NAME=value: $userLine"
                    continue
                }
                $userName = ConvertTo-CognacName $Matches[1]
                # A switch that also stands here under its new name: that line counts, as in Cognac.exe, also when a
                # line of the former name is left below it.
                if ($userName -eq $Matches[1]) { $userNew += $userName }
                elseif ($userName -in $userNew) { Write-Warning "user.env: skipped, $userName is set above: $userLine"; continue }
                $userValue = $Matches[2]
                if ($userValue -match '^"(.*)"$' -or $userValue -match "^'(.*)'$") { $userValue = $Matches[1] }
                # An empty value takes the variable away.
                if ($userValue) { Set-Item -LiteralPath "env:$userName" -Value $userValue }
                elseif (Test-Path -LiteralPath "env:$userName") { Remove-Item -LiteralPath "env:$userName" }
            }
        } catch {
            Write-Warning "user.env: $($_.Exception.Message) The game starts all the same."
        }
    }
    $userPs1 = Join-Path $here 'user.ps1'
    if (Test-Path -LiteralPath $userPs1 -PathType Leaf) {
        Write-Host "user.ps1: $userPs1"
        $beforeUserPs1 = @{}
        Get-ChildItem env: | Where-Object { $_.Name -match '^COGNAC_' } | ForEach-Object { $beforeUserPs1[$_.Name] = $_.Value }
        try {
            . $userPs1
        } catch {
            Write-Warning "user.ps1, line $($_.InvocationInfo.ScriptLineNumber): $($_.Exception.Message) The game starts all the same."
        }
        $ErrorActionPreference = 'Stop'
        Get-ChildItem env: | Where-Object { $_.Name -match '^(LARP|VICTORIA)_' } | Sort-Object Name -Descending | ForEach-Object {
            $name = ConvertTo-CognacName $_.Name
            # One that user.ps1 set under its new name too: that one counts, as in Cognac.exe.
            $new = [Environment]::GetEnvironmentVariable($name)
            if ($new -and $new -cne $beforeUserPs1[$name]) { Write-Warning "user.ps1: $($_.Name) skipped, $name is set there too" }
            else { Set-Item -LiteralPath "env:$name" -Value $_.Value }
            Remove-Item -LiteralPath "env:$($_.Name)"
        }
        Set-Location -LiteralPath $here
    }
    if ($CardTimes) {
        $env:COGNAC_CARD_TIMES = '1'
        $env:RUST_LOG = 'info'
    }
    $setHere = @()
    $ofProfile = @{}
    $safeSwitches = @()
    if ($SafeMode) {
        # After everything else, so that nothing turns an experimental feature back on for this start.
        # (An experimental row that is a line of the options file has no variable: it is left out below.)
        # (MFG-Unlocker is told 0: without the variable the runtime takes one it finds under bin\mfg by itself.)
        $safeSwitches = @($featureRows | Where-Object { $_.experimental -eq '1' -and $_.env } | ForEach-Object {
            "$($_.env)=$(if ($_.env -ceq 'COGNAC_MFG_UNLOCKER') { '0' })" })
        $safeSwitches += 'COGNAC_SAFE_MODE=1'
    }
    if ($CognacMode) {
        # Cognac diagnostics: retain actual render size and GPU/PSO counters for City runs.
        $env:RUST_LOG = 'info'
        $env:COGNAC_CACHE_DIR = Join-Path $here 'cache'
        $env:COGNAC_PIPELINE_CACHE_DIR = Join-Path $env:COGNAC_CACHE_DIR 'pipelines'
        $env:COGNAC_DATA_DIR = Join-Path $here 'data'
        $configFile = Join-Path $here 'cognac-settings.json'
        $cfg = Get-Content -Raw -Encoding UTF8 -LiteralPath $configFile | ConvertFrom-Json
        # Metro+ for one start, or another profile in its place. The two sharpening filters read the number
        # differently: RCAS at 1 is about as sharp as NIS at 0.4, so the number goes with the filter.
        $plusRows = 'upscaler_sharpener=rcas|dlss_reactive_mask=on|anisotropy_all=on|texture_pace=on|pipeline_prewarm=1024|fast_shaders=1'
        $fileProfile = $cfg.profile
        if ($ProfileOnce) { $cfg.profile = $ProfileOnce }
        # A safe start: Metro+'s options file turns the experimental rows on by itself, so the profile it is made from.
        if ($SafeMode -and $cfg.profile -ceq 'metro-plus') { $cfg.profile = 'metro' }
        if ($cfg.profile -ceq 'metro-plus' -and $fileProfile -cne 'metro-plus') {
            if ($cfg.sharp -ceq '0.4' -and $cfg.upscaler_sharpener -cne 'nis' -and 'sharpener-rcas' -cin $declared) { $cfg.sharp = '1' }
        }
        if ($fileProfile -ceq 'metro-plus' -and $cfg.profile -cne 'metro-plus') {
            # The rows the launcher writes into the file with Metro+ go with it, as when it is left in the launcher (a
            # safe start keeps the filter: it is none of the experimental rows).
            foreach ($row in $plusRows.Split('|')) {
                $name, $value = $row.Split('=')
                if ($ProfileOnce -and $cfg.$name -ceq $value) { $cfg.PSObject.Properties.Remove($name) }
            }
            if ($cfg.upscaler_sharpener -cne 'rcas') {
                if ($cfg.sharp -ceq '1') { $cfg.sharp = '0.4' } elseif ($cfg.sharp -ceq '0.8') { $cfg.sharp = '0.3' }
            }
        }
        $allowed = @{
            profile='console|metro|metro-plus|clear|quality|balanced|performance|stable25|city|classic'; console='series-s|series-x|ps5-pro'; output='1600x900|1920x1080|2560x1440|3840x2160'
            scale='0.333|0.375|0.42|0.45|0.5|0.58|0.667|1'; mode='borderless|windowed'; cap='25|30|40|60|120'
            hdr='0|1'; vsync='0|1'; tearing='0|1'; pacing='0|1'; upscaler='dlss|fsr|off'; preset='E|K|L|M'
            sharp='0|0.2|0.3|0.4|0.5|0.6|0.8|1'; af='8x|16x'
            controls='auto|mnk|pad'; prompts='auto|keys|xbox|playstation'; triggers='0|1'; mods='0|1'; intro='0|1'
            mips='512|1024|1536|2048|2560'; warm='0|1'
        }
        foreach ($key in $allowed.Keys) {
            if ($cfg.$key -isnot [string] -or $cfg.$key -cnotin $allowed[$key].Split('|')) { throw "Invalid Cognac setting: $key" }
        }
        # The optional keys (the table above): absent = the default (or the profile's own value); present = one of
        # its values, else the start stops; a feature this runtime does not declare is off for this start, with a
        # warning.
        $feature = @{}
        $inFile = @{}
        foreach ($row in $featureRows) {
            $value = $cfg.($row.key)
            $inFile[$row.key] = $null -ne $value
            if ($null -eq $value) {
                $value = $row.default
                foreach ($pair in @($row.profiles.Split('|') | Where-Object { $_ })) {
                    $pairProfile, $pairValue = $pair.Split('=')
                    if ($cfg.profile -ceq $pairProfile) { $value = $pairValue }
                }
            }
            if ($value -isnot [string] -or $value -cnotin $row.values.Split('|')) { throw "Invalid Cognac setting: $($row.key)" }
            $need = @($row.needs.Split('|') | Where-Object { $_ })
            $has = -not $need.Count -or @($need | Where-Object { $_ -cin $declared }).Count
            if ($row.kind -ceq 'line') {
                # A line of the options file: written when the settings file holds the key (also at its default, so
                # that it wins over the profile's own line) and the runtime declares the row.
                if (-not $has) {
                    if ($value -cne $row.default) {
                        Write-Warning "cognac-settings.json: $($row.key)=$value needs a runtime that declares $($need -join ' or ') (cognac-features.json): not written for this start"
                    }
                    $inFile[$row.key] = $false
                }
                $feature[$row.key] = $value
                continue
            }
            if ($value -cne $row.default) {
                if (-not $has) {
                    Write-Warning "cognac-settings.json: $($row.key)=$value needs a runtime that declares $($need -join ' or ') (cognac-features.json): off for this start"
                    $value = $row.default
                }
                foreach ($pair in @($row.valueNeeds.Split('|') | Where-Object { $_ })) {
                    $pairValue, $pairNeed = $pair.Split('=')
                    if ($value -ceq $pairValue -and $pairNeed -cnotin $declared) {
                        Write-Warning "cognac-settings.json: $($row.key)=$value needs a runtime that declares $pairNeed (cognac-features.json): off for this start"
                        $value = $row.default
                    }
                }
                $files = @($row.files.Split('|') | Where-Object { $_ })
                if ($value -cne $row.default -and $files.Count -and
                    -not @($files | Where-Object { Test-Path -LiteralPath (Join-Path $bin $_) -PathType Leaf }).Count) {
                    Write-Warning "cognac-settings.json: $($row.key)=$value needs bin\$($files -join ' or bin\'), which is not there: off for this start"
                    $value = $row.default
                }
            }
            $feature[$row.key] = $value
        }
        # The generator of this start: "auto" is FSR for 2x and MVFG (the runtime's own, any card) above, because
        # FSR makes one picture between two frames. A larger multiplier with FSR, or with a generator this runtime
        # does not declare, is off for this start.
        $high = '3x', '4x', '5x', '6x'
        if ($feature['fg_gen'] -ceq 'auto') {
            $feature['fg_gen'] = if ($feature['fg'] -cin $high) { 'mvfg' } else { 'fsr' }
            if ($feature['fg_gen'] -ceq 'mvfg' -and 'fg-mvfg' -cnotin $declared) {
                Write-Warning "cognac-settings.json: fg=$($feature['fg']) needs the MVFG generator, which this runtime does not declare (fg-mvfg): frame generation off for this start"
                $feature['fg'] = 'off'
            }
        }
        if ($feature['fg'] -cin $high -and $feature['fg_gen'] -ceq 'fsr') {
            Write-Warning "cognac-settings.json: fg=$($feature['fg']) with the FSR generator: FSR makes 2x only, frame generation off for this start"
            $feature['fg'] = 'off'
        }
        # Frame Warp goes with DLSS frame generation only where the runtime declares it, never with FSR's.
        if ($feature['frame_warp'] -ceq '1' -and $feature['fg'] -cne 'off') {
            $pairing = "frame-warp-with-$($feature['fg_gen'])-fg"
            if ($feature['fg_gen'] -cin 'fsr', 'xess' -or $pairing -cnotin $declared) {
                Write-Warning "cognac-settings.json: Frame Warp is not passed together with $($feature['fg_gen']) frame generation"
                $feature['frame_warp'] = '0'
            }
        }
        # The game options of a profile (tools/presets): settings-city-clear.ini keeps the title's own water,
        # particle and lighting quality, mirrors medium (Quality, and the older "classic"); settings-city-v2.ini
        # lowers those for frame time and keeps full textures (City Clear, Balanced, Performance, Stable 25, City).
        # The render scale, frame cap and pacing come from cognac-settings.json (the launcher sets them with a profile).
        $cityPreset = $cfg.profile -notin @('quality', 'classic')
        $pro = $cfg.console -ceq 'ps5-pro'
        $consoleDetails = $cfg.profile -ceq 'console'
        $presetName = if ($pro) {
            'settings-ps5-pro.ini'
        } elseif ($consoleDetails -and $cfg.console -ceq 'series-s') {
            'settings-city-clear.ini'
        } elseif ($consoleDetails) {
            'settings-series-x-performance.ini'
        } elseif ($cfg.profile -eq 'metro') {
            'settings-metro.ini'
        } elseif ($cfg.profile -eq 'metro-plus') {
            # Metro with the new picture rows of the layer (not verified in the game yet).
            'settings-metro-plus.ini'
        } elseif ($cityPreset) {
            'settings-city-v2.ini'
        } else {
            'settings-city-clear.ini'
        }
        $preset = Join-Path $here "tools/presets/$presetName"
        $profile = Join-Path $env:COGNAC_DATA_DIR '7952987A/settings-ab.ini'
        New-Item -ItemType Directory -Force (Split-Path -Parent $profile) | Out-Null
        Copy-Item -LiteralPath $preset -Destination $profile
        $SeriesS = ($cfg.console -eq 'series-s')
        if ($cfg.intro -eq '1') { $Intro = $true }
        $scale = $cfg.scale
        # COGNAC_CITY_DETAIL replaces the sharpening pass the player chose (`sharp`) with a filter that hardly
        # sharpens and dims small highlights: no profile turns it on any more. It is the optional key `detail`.
        $profileSwitches = @()
        if ($pro) { $profileSwitches += 'COGNAC_PROFILE_NAME=PS5-Pro' }
        elseif ($consoleDetails) { $profileSwitches += "COGNAC_PROFILE_NAME=$($cfg.console)" }
        $optionLines = @{ picture = @(); untested = @() }
        $skipRows = @()
        if ($SafeMode) { $skipRows = @($featureRows | Where-Object { $_.experimental -eq '1' } | ForEach-Object { $_.key }) }
        foreach ($row in $featureRows) {
            if ($row.key -cin $skipRows) { continue }
            $value = $feature[$row.key]
            if ($row.kind -ceq 'line') {
                if ($inFile[$row.key]) { $optionLines[$row.section] += "$($row.option) = $value" }
                continue
            }
            if ($row.kind -ceq 'lines') {
                if ($value -ceq '1') { $optionLines[$row.section] += @($row.lines.Split('|')) }
                continue
            }
            if ($row.with) {
                $parent = $featureRows | Where-Object { $_.key -ceq $row.with }
                if ($row.with -cin $skipRows -or $feature[$row.with] -ceq $parent.default) { continue }
            }
            if ($row.emit -ceq 'on' -and $value -ceq $row.default) { continue }
            $profileSwitches += "$($row.env)=$(if ($row.kind -ceq 'flag') { '1' } else { $value })"
            if ($row.kind -ceq 'flag') {
                if ($row.lines) { $optionLines[$row.section] += @($row.lines.Split('|')) }
                foreach ($pair in @($row.soft.Split('|') | Where-Object { $_ })) {
                    $softName, $softValue = $pair.Split('=')
                    $own = $null
                    if (Test-Path -LiteralPath "env:$softName") { $own = (Get-Item -LiteralPath "env:$softName").Value }
                    foreach ($item in ($Set | ForEach-Object { $_ -split '[,;]' })) {
                        if ($item.Trim() -match '^([A-Za-z_][A-Za-z0-9_]*)=(.*)$' -and (ConvertTo-CognacName $Matches[1]) -ceq $softName) {
                            $own = $Matches[2]
                        }
                    }
                    if ($own) {
                        $why = if ($softName -ceq 'COGNAC_SUBRENDER_WORKERS') { ": the title's async compute stays off with 6 or more threads" } else { '' }
                        Write-Warning "$softName=$own is your own value (user.env, user.ps1 or -Set) and is kept$why"
                    } else {
                        $profileSwitches += "$softName=$softValue"
                    }
                }
            }
        }
        if ($CognacMode -eq 'fast' -and -not $pro) {
            $scale = '0.375'
            if (-not $cityPreset) {
                Add-Content -LiteralPath $profile -Value 'water_reflection_res_x = 256', 'water_reflection_res_y = 128' -Encoding ascii
            }
        } elseif ($CognacMode -eq 'stages') {
            $profileSwitches += 'COGNAC_SUBMIT_STAGES=1'
        }
        # The option lines of the optional switches, after the profile's own: the layer takes a key's last line, in
        # any section; a key it does not know is reported in its log and skipped.
        $appended = @()
        foreach ($section in 'picture', 'untested') {
            if ($optionLines[$section].Count) { $appended += "[$section]"; $appended += $optionLines[$section] }
        }
        if ($appended.Count) {
            Add-Content -LiteralPath $profile -Encoding ascii -Value (
                @('', '; Appended by bin\launch.ps1 from cognac-settings.json (the optional switches).') + $appended)
        }
        # Let the memory manager use distinct render targets when the adapter has room.
        if ($cityPreset) { Remove-Item Env:COGNAC_ALIAS_SHARE -ErrorAction SilentlyContinue }
        $env:COGNAC_MFG_UNLOCKER = '0'
        $opt['frame_rate'] = $cfg.cap
        $profileSwitches += @(
            'COGNAC_CITY_FPS=ab', "COGNAC_RESOLUTION=$($cfg.output)", "COGNAC_UPSCALER=$($cfg.upscaler)",
            "COGNAC_UPSCALER_SCALE=$scale", "COGNAC_DLSS_PRESET=$($cfg.preset)",
            "COGNAC_ANISOTROPY=$($cfg.af)", "COGNAC_SHARPENING=$($cfg.sharp)",
            "COGNAC_DISPLAY_MODE=$($cfg.mode)", "COGNAC_FRAME_RATE=$($cfg.cap)", "COGNAC_KEPT_MIPS_MB=$($cfg.mips)",
            "COGNAC_WARM_MANIFEST=$($cfg.warm)", "COGNAC_DS_TRIGGERS=$($cfg.triggers)", "COGNAC_PROMPTS=$($cfg.prompts)"
        )
        if ($cfg.hdr -eq '1') { $profileSwitches += 'COGNAC_HDR=1' }
        if ($cfg.controls -ne 'auto') { $profileSwitches += "COGNAC_CONTROLS=$($cfg.controls)" }
        if ($cfg.mods -eq '0') { $profileSwitches += 'COGNAC_NO_MODS=1' }
        if ($cfg.vsync -eq '1') { $profileSwitches += 'COGNAC_VSYNC=1' }
        if ($cfg.vsync -eq '1' -or $cfg.tearing -eq '0') { $profileSwitches += 'COGNAC_NO_TEARING=1' }
        if ($cfg.pacing -eq '1') { $profileSwitches += 'COGNAC_EVEN_PACING=1' }
        Write-Host "Cognac $($cfg.profile) | $($cfg.output) x $scale | $($cfg.upscaler) | $($cfg.cap) FPS"
        foreach ($item in $profileSwitches) { $name, $value = $item -split '=', 2; $ofProfile[$name] = $value }
        $Set = $profileSwitches + $Set
    }
    $Set = @($Set) + $safeSwitches
    foreach ($item in ($Set | ForEach-Object { $_ -split '[,;]' })) {
        $item = $item.Trim()
        if (-not $item) { continue }
        if ($item -notmatch '^([A-Za-z_][A-Za-z0-9_]*)=(.*)$') { throw "-Set: not NAME=VALUE: $item" }
        $name = ConvertTo-CognacName $Matches[1]
        $value = $Matches[2]
        # The profile's own come first in the list: another value for one of them is from -Set.
        if ($ofProfile.ContainsKey($name) -and $value -cne $ofProfile[$name]) {
            Write-Warning "-Set: $name=$value for this start, not the profile's $($ofProfile[$name])"
        }
        if ($value) { Set-Item -LiteralPath "env:$name" -Value $value }
        elseif (Test-Path -LiteralPath "env:$name") { Remove-Item -LiteralPath "env:$name" }
        $setHere += "$name=$value"
    }
    if ($WarmCache) {
        $env:COGNAC_PRELOAD = '1'
        $env:RUST_LOG = 'info'
        Remove-Item Env:COGNAC_FRAME_TIMES -ErrorAction SilentlyContinue
        $setHere += 'COGNAC_PRELOAD=1'
    }
    if ($setHere.Count) { Write-Host "for this start only: $($setHere -join ' ')" }
    if ($Label -and $Label -notmatch '^[A-Za-z0-9_.-]{1,40}$') { throw "-Label: letters, digits, _ . - only (at most 40): $Label" }
    if (-not $Label -and -not $WarmCache) { $Label = 'play' }
    $started = Get-Date
    $args_ = @('run', "`"$title`"", '--execute')
    if ($SeriesS) { $args_ += @('--console', 'series-s') }
    elseif ($CognacMode -and ($pro -or $consoleDetails)) { $args_ += @('--console', 'series-x') }
    if ($opt['stream_budget'] -ne 'default') { $args_ += @('--stream-budget', $opt['stream_budget']) }
    $args_ += '--'
    if (-not $Intro) { $args_ += '-skipToIIS' }
    # Display the build name in the same console used by the batch launchers.
    $buildFile = Join-Path $here 'BUILD.txt'
    $buildName = 'Cognac'
    if (Test-Path -LiteralPath $buildFile) { $buildName = Get-Content -LiteralPath $buildFile -TotalCount 1 }
    Write-Host "===== $buildName ====="
    Write-Host "game: $title, as an Xbox Series $(if ($SeriesS) { 'S' } else { 'X' })"
    Write-Host "Runtime: $($opt['frame_rate']) frames a second, stream budget $($opt['stream_budget'])"
    Write-Host "cache: $($env:COGNAC_CACHE_DIR)"
    Write-Host "log:  $log"
    if ($Launcher) {
        Write-Output "@leonida log=$log"
        if ($WarmCache) { Write-Output '@leonida stage=pipelines' }
    }
    # NVIDIA keeps the shader heap per program name: the profile made for VictoriaEngine.exe does not cover
    # Cognac.exe, and without it a 12 GB card runs on the driver's 512 MiB heap (device removed in the city).
    # Asked once, with Windows' administrator prompt; a refusal starts the game all the same.
    $cognacExe = Join-Path $bin 'Cognac.exe'
    if (-not $WarmCache) {
        # Windows PowerShell turns a native program's stderr into errors: read it with them allowed.
        $heap = ''
        try {
            $ErrorActionPreference = 'Continue'
            $heap = (& $cognacExe nv-profile 2>&1 | Out-String)
        } catch {
        } finally {
            $ErrorActionPreference = 'Stop'
        }
        if ($heap -match 'in no profile, shader heap not set') {
            Write-Host 'NVIDIA: Cognac.exe has no shader heap profile yet; asking Windows for administrator rights to set 2048 MiB once.'
            try {
                $nv = Start-Process -FilePath $cognacExe -ArgumentList 'nv-profile', '--mb', '2048', '--driver-cache', 'off' `
                    -Verb RunAs -Wait -PassThru
                Write-Host "nv-profile exit $($nv.ExitCode)"
            } catch {
                Write-Warning "NVIDIA shader heap not set ($($_.Exception.Message)). In an administrator PowerShell: & '$cognacExe' nv-profile --mb 2048"
            }
        }
    }
    # The log and the frame times at the root are the last session's. Start-Process empties the log before there is a
    # process at all, the game empties frames.csv at its first picture: both step aside first, as *.last.
    $rootFiles = @($log)
    if (-not $WarmCache) { $rootFiles += Join-Path $logs 'frames.csv' }
    $aside = @()
    try {
        $cut = Get-Item -LiteralPath $log, "$log.err" -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum
        if ($cut.Count -eq 2 -and $cut.Sum -gt 0) {
            # That session's script was ended (window closed, stopped by force, power cut) before it could join the
            # two files and keep the session: it is kept now, without run.txt.
            $lost = Join-Path $logs ('runs\' + (Get-Item -LiteralPath $log).LastWriteTime.ToString('yyyy-MM-dd_HH-mm-ss') + '_unfinished')
            Get-Content -LiteralPath "$log.err" | Add-Content -LiteralPath $log
            Remove-Item -LiteralPath "$log.err"
            New-Item -ItemType Directory -Force $lost | Out-Null
            $rootFiles | Where-Object { Test-Path -LiteralPath $_ } | ForEach-Object { Copy-Item -LiteralPath $_ -Destination $lost }
            Write-Host "the last session was cut off; its logs are kept in $lost"
        }
        foreach ($file in $rootFiles) {
            # An empty one (a start that was cancelled at once) has nothing to keep.
            if ((Get-Item -LiteralPath $file -ErrorAction SilentlyContinue).Length -gt 0) {
                Move-Item -LiteralPath $file -Destination "$file.last" -Force
                $aside += $file
            }
        }
    } catch {
        Write-Warning "The last session's logs were not put aside: $($_.Exception.Message)"
    }
    try {
        $p = Start-Process -FilePath $cognacExe -ArgumentList $args_ -NoNewWindow -PassThru `
            -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    } catch {
        # Nothing was started: the last session's files come back.
        $refused = $_
        Get-Item -LiteralPath "$log.err" -ErrorAction SilentlyContinue | Where-Object { $_.Length -eq 0 } | Remove-Item -ErrorAction SilentlyContinue
        foreach ($file in $aside) { Move-Item -LiteralPath "$file.last" -Destination $file -Force -ErrorAction SilentlyContinue }
        throw $refused
    }
    $null = $p.Handle
    if ($Launcher -and -not $WarmCache) { Write-Output "@leonida stage=run pid=$($p.Id)" }
    $p.WaitForExit()
    Get-Content "$log.err" | Add-Content $log
    Remove-Item -LiteralPath "$log.err"
    $exitCode = $p.ExitCode
    if ($WarmCache -and $exitCode -eq 0) {
        # A zero from a normal or interrupted title exit is not evidence that
        # the cache writer flushed. Check the runtime's completion record.
        $done = Select-String -LiteralPath $log -SimpleMatch 'pipelines: preload done, leaving' | Select-Object -Last 1
        $line = if ($done) { $done.Line -replace '\x1b\[[0-9;]*m', '' } else { '' }
        if ($line -match '\bblobs_not_written=0\b') {
            Write-Host 'Cognac pipeline cache is ready.'
            if ($Launcher) { Write-Output '@leonida stage=end verdict=prepared' }
        } else {
            Write-Warning 'Pipeline prewarm ended without confirming that all blobs were written. See prewarm.log.'
            $exitCode = 1
        }
    }
    Write-Host "exit $exitCode"
    if ($Label) {
        $runDir = Join-Path $logs ('runs\' + $started.ToString('yyyy-MM-dd_HH-mm-ss') + '_' + $Label)
        New-Item -ItemType Directory -Force $runDir | Out-Null
        Copy-Item -LiteralPath $log -Destination $runDir
        if ($CognacMode) {
            # The options file this start really used (the profile's, with the lines appended above) and the
            # settings file, for comparing two sessions. A copy that fails only warns.
            foreach ($pair in @(@($profile, 'options.ini'), @($configFile, 'cognac-settings.json'))) {
                try {
                    Copy-Item -LiteralPath $pair[0] -Destination (Join-Path $runDir $pair[1]) -ErrorAction Stop
                } catch {
                    Write-Warning "$($pair[1]) was not copied into the session folder: $($_.Exception.Message)"
                }
            }
        }
        $framesFile = Join-Path $logs 'frames.csv'
        if (-not $WarmCache -and (Test-Path -LiteralPath $framesFile) -and (Get-Item -LiteralPath $framesFile).LastWriteTime -ge $started) {
            Copy-Item -LiteralPath $framesFile -Destination $runDir
        }
        $exe = Join-Path $bin 'Cognac.exe'
        $digest = [Security.Cryptography.SHA256]::Create()
        try {
            $stream = [IO.File]::OpenRead($exe)
            try {
                $exeHash = [BitConverter]::ToString($digest.ComputeHash($stream)).Replace('-', '')
            } finally {
                $stream.Dispose()
            }
        } finally {
            $digest.Dispose()
        }
        @(
            "label    $Label",
            "exe      $exeHash",
            "started  $($started.ToString('o'))",
            "ended    $((Get-Date).ToString('o'))",
            "exit     $exitCode",
            "set      $($setHere -join ' ')",
            "series-s $SeriesS; card times $CardTimes"
            if ($ProfileOnce) { "profile  $ProfileOnce (for this start only; cognac-settings.json here holds the standing one)" }
        ) | Set-Content -LiteralPath (Join-Path $runDir 'run.txt') -Encoding ascii
        Write-Host "logs kept in $runDir"
    }
    exit $exitCode
} finally {
    $runtimeLock.Dispose()
}
