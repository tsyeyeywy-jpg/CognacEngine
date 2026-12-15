# Cognac Next launch entry point (experimental runtime: a modified build of VODKA v0.7.4, see UPSTREAM-VODKA.md).
# The Cognac launcher starts it as it starts the stable runtime:
#   bin\launch.ps1 -GameDirectory <folder> -CognacMode clear -Launcher -Label <name> [-SeriesS] [-WarmCache] [-Set ...]
# Same switches, same cognac-settings.json, same "@leonida" lines as the stable package's bin\launch.ps1, with what
# differs for this runtime said where it is done:
#   - bin\Cognac.exe here reads LARP_* names; it takes the COGNAC_* names set below itself (apps/larp/src/cognac.rs)
#     and says in its log which ones it has no reader for (COGNAC_CITY_FPS, COGNAC_CITY_NATIVE_MATH, ...).
#   - The title's options go to data\<title id>\settings.ini (VODKA has one settings file, no settings-ab.ini), from
#     tools\presets\<profile>.ini in VODKA's key names, with the lines of user-settings.ini (yours, optional) last.
#   - Frame Warp, Neural Rendering, Ray Reconstruction and the rain fix are keys of that file in VODKA, not
#     variables: COGNAC_FRAME_WARP, COGNAC_NEURAL_RENDERING, COGNAC_NEURAL_RENDERING_SCALE, COGNAC_RR and
#     COGNAC_RAIN_FIX (from cognac-settings.json, user.env, user.ps1 or -Set) are written there and not passed on.
#   - -WarmCache runs the runtime's own preparation (Cognac.exe prepare-shaders), which never starts the title.
#   - Nothing asks for administrator rights and nothing touches the NVIDIA driver profile: the profile of the name
#     Cognac.exe that the stable runtime's launcher made applies to this program too.
#   - cache\, data\ and logs\ are this package's own: a cache or data folder made by another runtime is refused.
# -Set NAME=VALUE[,NAME=VALUE...]: switches for this start only, set after user.env and user.ps1 (so they win), never
# written anywhere. -Label NAME: when the game ends, logs\play.log, logs\frames.csv (one line per frame), the settings
# and the title's options are copied to logs\runs\<start time>_<NAME>\ with run.txt (the exe's SHA-256, the switches
# set here, start and end).
# -SafeMode (or COGNAC_SAFE_MODE=1 from -Set): the experimental features (Frame Warp, Neural Rendering) are off for
# this start only, whatever cognac-settings.json, user.env, user.ps1 or -Set say; the program refuses them as well.
param(
    [switch]$Intro, [switch]$SeriesS, [switch]$CardTimes,
    [string[]]$Set = @(), [string]$Label = '',
    [ValidateSet('clear', 'fast', 'stages')][string]$CognacMode,
    [string]$GameDirectory, [switch]$WarmCache, [switch]$Launcher, [switch]$SafeMode
)
$ErrorActionPreference = 'Stop'
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin
$utf8 = New-Object Text.UTF8Encoding($false)

# A switch of another prefix (LARP_*, VICTORIA_*), from user.env, user.ps1 or -Set, is read as COGNAC_*.
function ConvertTo-CognacName([string]$name) { $name -replace '^(LARP|VICTORIA)_', 'COGNAC_' }
function Test-On([string]$value) { $value -and $value.Trim() -notin '0', 'off', 'false', 'no' }

# cache\ and data\ are made by this runtime only: the stable Cognac runtime keeps files of the same names in the
# same layout (created-pipelines.bin, larp-image-*.dll, dstorage\data.bin, saves\), which this one would rewrite.
$ownMark = '.cognac-next'
function Assert-OwnFolder([string]$dir, [string]$what) {
    $mark = Join-Path $dir $ownMark
    if (Test-Path -LiteralPath $dir -PathType Container) {
        $others = @(Get-ChildItem -LiteralPath $dir -Force | Where-Object { $_.Name -ne $ownMark })
        if ($others.Count -and -not (Test-Path -LiteralPath $mark -PathType Leaf)) {
            throw "Cognac Next: the $what folder $dir was not made by this runtime (no $ownMark in it). It must have a folder of its own: the stable Cognac runtime's $what is never shared. For your saves use tools\import-saves.ps1, which copies them."
        }
    } else {
        New-Item -ItemType Directory -Force $dir | Out-Null
    }
    if (-not (Test-Path -LiteralPath $mark -PathType Leaf)) {
        [IO.File]::WriteAllText($mark, "This folder belongs to Cognac Next (the experimental runtime built from VODKA v0.7.4).`r`nbin\launch.ps1 refuses a $what folder without this file.`r`n", $utf8)
    }
}

if ($GameDirectory) {
    $gameDir = $GameDirectory
} else {
    $gameFile = Join-Path $here 'game-dir.txt'
    if (-not (Test-Path -LiteralPath $gameFile -PathType Leaf)) { throw 'no game-dir.txt: pass -GameDirectory, or write the game folder into game-dir.txt' }
    $gameDir = (Get-Content -LiteralPath $gameFile -TotalCount 1).Trim()
}
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path -LiteralPath $title)) { throw "no game at ${title}" }

# options.ini (optional, as in the stable package): `key = value` lines, `;` starts a comment.
$ini = Join-Path $here 'options.ini'
$opt = @{ frame_rate = '60'; stream_budget = 'default' }
if (Test-Path -LiteralPath $ini) {
    foreach ($line in Get-Content -LiteralPath $ini) {
        $t = ($line -replace '[;#].*$', '').Trim()
        if (-not $t) { continue }
        $k, $v = $t -split '=', 2 | ForEach-Object { $_.Trim().ToLowerInvariant() }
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
$env:COGNAC_DATA_DIR = Join-Path $here 'data'
$env:COGNAC_WARM_MANIFEST = '1'
$env:COGNAC_FRAME_RATE = $opt['frame_rate']
$env:COGNAC_DLSS_PATH = Join-Path $bin 'dlss'
$env:COGNAC_FSR_PATH = Join-Path $bin 'fsr'
$env:COGNAC_DS_TRIGGERS = '1'
$env:COGNAC_PROMPTS = 'auto'
# Plain text in the log (the program colours its lines for a console otherwise).
if (-not $env:NO_COLOR) { $env:NO_COLOR = '1' }

# The optional switches of cognac-settings.json: settings key -> variable. This block is the launcher's own table
# (launcher/cognac/backend/features.py prints it), pasted unchanged so that the launcher knows which keys this script
# handles itself. Every key is OPTIONAL: a settings file without it starts with the feature off. A row that `needs`
# a feature, or a value named in `valueNeeds`, is taken only when this runtime declares that feature in
# cognac-features.json. `with`: only while that other key is on. `files`: one of these under bin\ must be there.
# >>> cognac-features (generated: python -I launcher\cognac\backend\features.py; do not edit by hand)
$featureRows = @(
    @{ key = 'detail'; env = 'COGNAC_CITY_DETAIL'; kind = 'flag'; values = '0|1'; default = '0'; emit = 'on'; needs = ''; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
    @{ key = 'texture_detail'; env = 'COGNAC_TEXTURE_DETAIL'; kind = 'choice'; values = '0|1|2'; default = '0'; emit = 'always'; needs = ''; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
    @{ key = 'reflex'; env = 'COGNAC_REFLEX'; kind = 'choice'; values = 'preset|off|on|boost'; default = 'preset'; emit = 'on'; needs = 'reflex'; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
    @{ key = 'fg'; env = 'COGNAC_FRAME_GENERATION'; kind = 'choice'; values = 'off|2x|3x|4x|5x|6x'; default = 'off'; emit = 'always'; needs = ''; valueNeeds = '3x=fg-3x|4x=fg-4x|5x=fg-5x|6x=fg-6x'; with = ''; files = ''; experimental = '0' }
    @{ key = 'fg_gen'; env = 'COGNAC_FRAME_GENERATOR'; kind = 'choice'; values = 'auto|fsr|dlss|mvfg'; default = 'auto'; emit = 'always'; needs = ''; valueNeeds = 'dlss=fg-dlss|mvfg=fg-mvfg'; with = 'fg'; files = ''; experimental = '0' }
    @{ key = 'mfg_unlocker'; env = 'COGNAC_MFG_UNLOCKER'; kind = 'flag'; values = '0|1'; default = '0'; emit = 'on'; needs = 'mfg-unlocker'; valueNeeds = ''; with = ''; files = 'mfg\MFGUnlocker.dll'; experimental = '0' }
    @{ key = 'frame_warp'; env = 'COGNAC_FRAME_WARP'; kind = 'flag'; values = '0|1'; default = '0'; emit = 'on'; needs = 'frame-warp'; valueNeeds = ''; with = ''; files = ''; experimental = '1' }
    @{ key = 'frame_warp_deg'; env = 'COGNAC_FRAME_WARP_MAX_DEG'; kind = 'choice'; values = '1.0|1.1|1.2|1.3|1.4|1.5|1.6|1.7|1.8|1.9|2.0|2.1|2.2|2.3|2.4|2.5|2.6|2.7|2.8|2.9|3.0|3.1|3.2|3.3|3.4|3.5|3.6|3.7|3.8|3.9|4.0'; default = '1.9'; emit = 'always'; needs = 'frame-warp'; valueNeeds = ''; with = 'frame_warp'; files = ''; experimental = '1' }
    @{ key = 'neural'; env = 'COGNAC_NEURAL_RENDERING'; kind = 'flag'; values = '0|1'; default = '0'; emit = 'on'; needs = 'neural-rendering'; valueNeeds = ''; with = ''; files = 'dlss\nvngx_dlssnr.dll|dlss-nr-compat\nvngx_dlssnr.dll'; experimental = '1' }
    @{ key = 'weather_fix'; env = 'COGNAC_WEATHER_FIX'; kind = 'flag'; values = '0|1'; default = '0'; emit = 'on'; needs = 'weather-fix|rain-fix'; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
    @{ key = 'weather'; env = 'COGNAC_WEATHER'; kind = 'choice'; values = 'default|clear|rain|thunder|fog|overcast'; default = 'default'; emit = 'on'; needs = 'weather'; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
    @{ key = 'time'; env = 'COGNAC_TIME_OF_DAY'; kind = 'choice'; values = 'default|morning|day|evening|night|cycle'; default = 'default'; emit = 'on'; needs = 'time-of-day'; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
    @{ key = 'clock'; env = 'COGNAC_GAME_CLOCK'; kind = 'flag'; values = '0|1'; default = '0'; emit = 'on'; needs = 'game-clock'; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
)
# <<< cognac-features
# Cognac Next's own optional keys (VODKA features the launcher's table has no row for), read the same way. The
# launcher may drop keys it does not know when it saves cognac-settings.json: they can stand in user.env as well
# (COGNAC_RR=1, COGNAC_RAIN_FIX=1, COGNAC_NEURAL_RENDERING_SCALE=50, COGNAC_SHARPENER=cas).
$nextRows = @(
    @{ key = 'rr'; env = 'COGNAC_RR'; kind = 'flag'; values = '0|1'; default = '0'; emit = 'on'; needs = 'ray-reconstruction'; valueNeeds = ''; with = ''; files = 'dlss\nvngx_dlssd.dll'; experimental = '0' }
    @{ key = 'rain_fix'; env = 'COGNAC_RAIN_FIX'; kind = 'flag'; values = '0|1'; default = '0'; emit = 'on'; needs = 'rain-fix'; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
    @{ key = 'nr_scale'; env = 'COGNAC_NEURAL_RENDERING_SCALE'; kind = 'choice'; values = '100|75|50|25'; default = '100'; emit = 'on'; needs = 'neural-rendering'; valueNeeds = ''; with = 'neural'; files = ''; experimental = '1' }
    @{ key = 'sharpener'; env = 'COGNAC_SHARPENER'; kind = 'choice'; values = 'rcas|cas'; default = 'rcas'; emit = 'on'; needs = ''; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
    # The title's own asynchronous compute (see "Asynchronous compute" below). Left out by a safe start.
    @{ key = 'async_compute'; env = 'COGNAC_ASYNC_COMPUTE'; kind = 'flag'; values = '0|1'; default = '0'; emit = 'on'; needs = 'async-compute'; valueNeeds = ''; with = ''; files = ''; experimental = '1' }
    # kind line, under the launcher's names as in the stable package: `key = value` in settings.ini, written when
    # cognac-settings.json holds the key (also at its default) and this runtime declares the feature.
    @{ key = 'anisotropy_all'; env = ''; kind = 'line'; values = 'off|on'; default = 'off'; emit = 'on'; needs = 'anisotropy-all'; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
    @{ key = 'texture_pace'; env = ''; kind = 'line'; values = 'off|on'; default = 'off'; emit = 'on'; needs = 'texture-pace'; valueNeeds = ''; with = ''; files = ''; experimental = '0' }
)
$allRows = @($featureRows) + @($nextRows)
# What this runtime can do: cognac-features.json ({"format":1,"label":...,"experimental":true,"features":[...]}).
# cognac-runtime.json stays exactly {"format":1,"runtime":"Cognac"}: released launchers refuse any other shape.
$declared = @()
$featuresFile = Join-Path $here 'cognac-features.json'
if (Test-Path -LiteralPath $featuresFile -PathType Leaf) {
    try {
        $manifest = Get-Content -Raw -Encoding UTF8 -LiteralPath $featuresFile | ConvertFrom-Json
        if ($manifest.features) { $declared = @($manifest.features | Where-Object { $_ -is [string] }) }
    } catch {
        Write-Warning "cognac-features.json: $($_.Exception.Message) No optional feature is passed."
    }
}

$logs = Join-Path $here 'logs'
New-Item -ItemType Directory -Force $logs | Out-Null
Assert-OwnFolder $env:COGNAC_CACHE_DIR 'cache'
Assert-OwnFolder $env:COGNAC_DATA_DIR 'data'
# The launcher and a start by hand share the same save, logs and cache directories.
$lockPath = Join-Path $logs 'runtime.lock'
try {
    $runtimeLock = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
} catch [IO.IOException] {
    throw "Cannot lock this Cognac Next installation. Close its running game or preparation ($lockPath)."
}
$log = Join-Path $logs $(if ($WarmCache) { 'prewarm.log' } else { 'play.log' })
# One line per presented frame, as the stable package asks for it (user.env with COGNAC_FRAME_TIMES= takes it away).
$framesFile = Join-Path $logs 'frames.csv'
$env:COGNAC_FRAME_TIMES = $framesFile
Set-Location -LiteralPath $here

try {
    # Your own settings: user.env and user.ps1 in the package's folder. No package carries them, so an update never
    # replaces them. They are read after the settings above and before the game starts, so what they set wins. A
    # mistake in them is reported and the game starts all the same.
    $userEnv = Join-Path $here 'user.env'
    if (Test-Path -LiteralPath $userEnv -PathType Leaf) {
        Write-Host "user.env: $userEnv"
        try {
            # NAME=value lines, taken as written (nothing in them is run); `#` or `;` starts a comment line.
            foreach ($userLine in Get-Content -LiteralPath $userEnv) {
                $userText = $userLine.Trim()
                if (-not $userText -or $userText -match '^[#;]') { continue }
                if ($userText -notmatch '^([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$') {
                    Write-Warning "user.env: skipped, not NAME=value: $userLine"
                    continue
                }
                $userName = ConvertTo-CognacName $Matches[1]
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
        try {
            . $userPs1
        } catch {
            Write-Warning "user.ps1, line $($_.InvocationInfo.ScriptLineNumber): $($_.Exception.Message) The game starts all the same."
        }
        $ErrorActionPreference = 'Stop'
        Get-ChildItem env: | Where-Object { $_.Name -match '^(LARP|VICTORIA)_' } | ForEach-Object {
            $name = ConvertTo-CognacName $_.Name
            Set-Item -LiteralPath "env:$name" -Value $_.Value
            Remove-Item -LiteralPath "env:$($_.Name)"
        }
        Set-Location -LiteralPath $here
    }
    if ($CardTimes) {
        $env:COGNAC_CARD_TIMES = '1'
        $env:RUST_LOG = 'info'
    }
    $setHere = @()
    $safeSwitches = @()
    if ($SafeMode) {
        # After everything else, so that nothing turns an experimental feature back on for this start.
        $safeSwitches = @($allRows | Where-Object { $_.experimental -eq '1' } | ForEach-Object { "$($_.env)=" })
        $safeSwitches += 'COGNAC_SAFE_MODE=1'
    }
    $presetText = $null
    $presetName = ''
    $optionLines = [ordered]@{}
    if ($CognacMode) {
        $env:RUST_LOG = 'info'
        $env:COGNAC_CACHE_DIR = Join-Path $here 'cache'
        $env:COGNAC_DATA_DIR = Join-Path $here 'data'
        $configFile = Join-Path $here 'cognac-settings.json'
        $cfg = Get-Content -Raw -Encoding UTF8 -LiteralPath $configFile | ConvertFrom-Json
        $allowed = @{
            profile='metro|clear|quality|balanced|performance|stable25|city|classic'; console='series-s|series-x'; output='1600x900|1920x1080|2560x1440|3840x2160'
            scale='0.333|0.375|0.42|0.45|0.5|0.58|0.667|1'; mode='borderless|windowed'; cap='25|30|40|60|120'
            hdr='0|1'; vsync='0|1'; tearing='0|1'; pacing='0|1'; upscaler='dlss|fsr|off'; preset='E|K|L|M'
            # The package ships sharp = 1: RCAS here, NIS in the stable package, and by measurement RCAS 1 (its
            # full lobe) sharpens about as NIS 0.4 does; RCAS 0.4 is visibly softer.
            sharp='0|0.2|0.3|0.4|0.5|0.6|0.8|1'; af='8x|16x'
            controls='auto|mnk|pad'; prompts='auto|keys|xbox|playstation'; triggers='0|1'; mods='0|1'; intro='0|1'
            mips='512|1024|1536|2048|2560'; warm='0|1'
        }
        foreach ($key in $allowed.Keys) {
            if ($cfg.$key -isnot [string] -or $cfg.$key -cnotin $allowed[$key].Split('|')) { throw "Invalid Cognac setting: $key" }
        }
        # The optional keys (the two tables above): absent = the default; present = one of its values, else the
        # start stops; a feature this runtime does not declare is off for this start, with a warning.
        $feature = @{}
        foreach ($row in $allRows) {
            $value = $cfg.($row.key)
            if ($null -eq $value) { $value = $row.default }
            if ($value -isnot [string] -or $value -cnotin $row.values.Split('|')) { throw "Invalid Cognac setting: $($row.key)" }
            if ($value -cne $row.default) {
                $need = @($row.needs.Split('|') | Where-Object { $_ })
                if ($need.Count -and -not @($need | Where-Object { $_ -cin $declared }).Count) {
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
            if ($row.kind -ceq 'line' -and $null -ne $cfg.($row.key) -and $row.needs -cin $declared) { $optionLines[$row.key] = $value }
        }
        # The generator of this start. This runtime has DLSS frame generation (2x to 4x where Streamline or the
        # MFG Unlocker allows it) and FSR's (2x); "auto" leaves the choice to the runtime (DLSS where it can
        # generate, else FSR). FSR with a larger multiplier is off for this start.
        $high = '3x', '4x', '5x', '6x'
        if ($feature['fg'] -cin $high -and $feature['fg_gen'] -ceq 'fsr') {
            Write-Warning "cognac-settings.json: fg=$($feature['fg']) with the FSR generator: FSR makes 2x only, frame generation off for this start"
            $feature['fg'] = 'off'
        }
        # Frame Warp goes with DLSS frame generation (this runtime declares it), never with FSR's.
        if ($feature['frame_warp'] -ceq '1' -and $feature['fg'] -cne 'off') {
            $pairing = if ($feature['fg_gen'] -ceq 'auto') { 'frame-warp-with-dlss-fg' } else { "frame-warp-with-$($feature['fg_gen'])-fg" }
            if ($feature['fg_gen'] -cin 'fsr', 'xess' -or $pairing -cnotin $declared) {
                Write-Warning "cognac-settings.json: Frame Warp is not passed together with $($feature['fg_gen']) frame generation"
                $feature['frame_warp'] = '0'
            }
        }
        # The game options of a profile (tools\presets, in VODKA's key names): settings-metro.ini for Metro,
        # settings-city-clear.ini for Quality and the older "classic", settings-city-v2.ini for the others.
        $presetName = if ($cfg.profile -eq 'metro') {
            'settings-metro.ini'
        } elseif ($cfg.profile -notin @('quality', 'classic')) {
            'settings-city-v2.ini'
        } else {
            'settings-city-clear.ini'
        }
        $presetText = [IO.File]::ReadAllText((Join-Path $here "tools\presets\$presetName"))
        $SeriesS = ($cfg.console -eq 'series-s')
        if ($cfg.intro -eq '1') { $Intro = $true }
        $scale = $cfg.scale
        $profileSwitches = @()
        $skipRows = @()
        if ($SafeMode) { $skipRows = @($allRows | Where-Object { $_.experimental -eq '1' } | ForEach-Object { $_.key }) }
        foreach ($row in $allRows) {
            if ($row.key -cin $skipRows -or $row.kind -ceq 'line') { continue }
            if ($row.with) {
                $parent = $allRows | Where-Object { $_.key -ceq $row.with }
                if ($row.with -cin $skipRows -or $feature[$row.with] -ceq $parent.default) { continue }
            }
            $value = $feature[$row.key]
            if ($row.emit -ceq 'on' -and $value -ceq $row.default) { continue }
            # "auto" is the runtime's own choice of generator: nothing is passed.
            if ($row.key -ceq 'fg_gen' -and $value -ceq 'auto') { continue }
            $profileSwitches += "$($row.env)=$(if ($row.kind -ceq 'flag') { '1' } else { $value })"
        }
        if ($CognacMode -eq 'fast') { $scale = '0.375' }
        if ($CognacMode -eq 'stages') { Write-Warning '-CognacMode stages: this runtime has no COGNAC_SUBMIT_STAGES; started as clear' }
        if ($cfg.output -ceq '1600x900') { Write-Warning 'cognac-settings.json: output=1600x900 is not a size of this runtime (it has 1664x936 and 1280x720 near it): the title keeps its own size' }
        $opt['frame_rate'] = $cfg.cap
        $profileSwitches += @(
            "COGNAC_RESOLUTION=$($cfg.output)", "COGNAC_UPSCALER=$($cfg.upscaler)",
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
        Write-Host "Cognac Next $($cfg.profile) | $($cfg.output) x $scale | $($cfg.upscaler) | $($cfg.cap) FPS"
        $Set = $profileSwitches + $Set
    }
    $Set = @($Set) + $safeSwitches
    foreach ($item in ($Set | ForEach-Object { $_ -split '[,;]' })) {
        $item = $item.Trim()
        if (-not $item) { continue }
        if ($item -notmatch '^([A-Za-z_][A-Za-z0-9_]*)=(.*)$') { throw "-Set: not NAME=VALUE: $item" }
        $name = ConvertTo-CognacName $Matches[1]
        $value = $Matches[2]
        if ($value) { Set-Item -LiteralPath "env:$name" -Value $value }
        elseif (Test-Path -LiteralPath "env:$name") { Remove-Item -LiteralPath "env:$name" }
        $setHere += "$name=$value"
    }
    # A safe start asked for by the variable alone (an older launcher's -Set COGNAC_SAFE_MODE=1) is one too.
    $safe = [bool]$SafeMode -or (Test-On $env:COGNAC_SAFE_MODE)
    if ($safe) { $env:COGNAC_SAFE_MODE = '1' }

    # The cache and the data folder as they are after user.env, user.ps1 and -Set: still this runtime's own.
    Assert-OwnFolder $env:COGNAC_CACHE_DIR 'cache'
    Assert-OwnFolder $env:COGNAC_DATA_DIR 'data'

    # Keys of settings.ini in this runtime, not variables: taken out of the environment and written to the file.
    $titleId = '7952987A'
    $gameConfig = Join-Path $gameDir 'MicrosoftGame.config'
    if (Test-Path -LiteralPath $gameConfig -PathType Leaf) {
        $found = [regex]::Match([IO.File]::ReadAllText($gameConfig), '<TitleId>\s*([0-9A-Fa-f]{1,8})\s*</TitleId>')
        if ($found.Success) { $titleId = $found.Groups[1].Value.ToUpperInvariant().PadLeft(8, '0') }
    }
    $fileKeys = [ordered]@{}
    $warp = (-not $safe) -and (Test-On $env:COGNAC_FRAME_WARP)
    $neural = (-not $safe) -and (Test-On $env:COGNAC_NEURAL_RENDERING)
    $fileKeys['frame_warp'] = if ($warp) { 'on' } else { 'off' }
    $fileKeys['neural_rendering'] = if ($neural) { 'on' } else { 'off' }
    # Both need a library of NVIDIA's that is no part of this package (the launcher's Components page imports it).
    # Said here when it is not in place; the runtime says in its log how each stands (`frame warp  ...`, `neural  ...`).
    if ($warp -and -not (Test-Path -LiteralPath (Join-Path $bin 'dlss\nvngx_latewarp.dll') -PathType Leaf)) {
        Write-Warning "frame_warp is on, but bin\dlss\nvngx_latewarp.dll (NVIDIA Reflex 2) is not there: unless the driver's own models folder has it, the log will say 'frame warp  not there: refused'"
    }
    if ($neural -and -not ((Test-Path -LiteralPath (Join-Path $bin 'dlss\nvngx_dlssnr.dll') -PathType Leaf) -or
            (Test-Path -LiteralPath (Join-Path $bin 'dlss-nr-compat\nvngx_dlssnr.dll') -PathType Leaf))) {
        Write-Warning "neural is on, but neither bin\dlss\nvngx_dlssnr.dll (NVIDIA's) nor bin\dlss-nr-compat\nvngx_dlssnr.dll (the openNR build) is there: the log will say 'neural  not there: refused'"
    }
    $nrScale = "$($env:COGNAC_NEURAL_RENDERING_SCALE)".Trim().TrimEnd('%')
    if ($nrScale -and $nrScale -notin '100', '75', '50', '25') { Write-Warning "COGNAC_NEURAL_RENDERING_SCALE=$nrScale is not 100, 75, 50 or 25: 100 is used"; $nrScale = '' }
    $fileKeys['neural_rendering_scale'] = if ($nrScale) { "$nrScale%" } else { '100%' }
    $fileKeys['ray_reconstruction'] = if (Test-On $env:COGNAC_RR) { 'on' } else { 'off' }
    if ($null -ne $env:COGNAC_RAIN_FIX) { $fileKeys['rain_fix'] = if (Test-On $env:COGNAC_RAIN_FIX) { 'on' } else { 'off' } }
    foreach ($key in $optionLines.Keys) { $fileKeys[$key] = $optionLines[$key] }

    # Asynchronous compute (cognac-settings.json `async_compute`, or COGNAC_ASYNC_COMPUTE=1; off by default). The
    # runtime runs the title's four compute queues on a D3D12 compute queue of their own, but with more than the
    # title's five recording threads (it takes eight on 8 cores/16 threads) it turns the title's own asynchronous
    # compute off, and the profiles' options do too, so nothing reaches that queue. On: five recording threads
    # (COGNAC_SUBRENDER_WORKERS=5, read by the program as LARP_SUBRENDER_WORKERS) and the option line
    # `async_compute_enabled = on` after the profile's `off`. The price, from the runtime's source: three recording
    # threads fewer, and its Lighting and phase 11 splits are not placed (they hang on the hook that only added
    # threads bring). A thread count you set yourself (user.env, -Set) is kept; above five it wins and the title's
    # asynchronous compute stays off, which is said.
    $asyncState = 'off (default): the runtime adds recording threads, which turns the title''s own asynchronous compute off'
    if ((-not $safe) -and (Test-On $env:COGNAC_ASYNC_COMPUTE)) {
        $workers = "$($env:COGNAC_SUBRENDER_WORKERS)".Trim()
        $count = 0
        if ($workers -and -not [int]::TryParse($workers, [ref]$count)) { $count = 99 }
        if ($workers -and $count -gt 5) {
            Write-Warning "async_compute is on, but COGNAC_SUBRENDER_WORKERS=$workers was set by hand and is kept: above five recording threads the runtime turns the title's asynchronous compute off"
            $asyncState = "asked, but OFF: $workers recording threads set by hand (above five the title's switch is turned off)"
        } else {
            $env:COGNAC_SUBRENDER_WORKERS = '5'
            $fileKeys['async_compute_enabled'] = 'on'
            $queue = 'a D3D12 compute queue'
            if ("$($env:COGNAC_ONE_QUEUE)".Trim() -eq '1') { $queue = 'the graphics queue (COGNAC_ONE_QUEUE=1): no overlap' }
            $asyncState = "ON: 5 recording threads (the title's own), title option async_compute_enabled = on, its compute queues on $queue"
        }
    } elseif ($safe -and (Test-Path -LiteralPath 'env:COGNAC_ASYNC_COMPUTE')) {
        Remove-Item -LiteralPath 'env:COGNAC_ASYNC_COMPUTE'
    }
    foreach ($name in 'COGNAC_FRAME_WARP', 'COGNAC_NEURAL_RENDERING', 'COGNAC_NEURAL_RENDERING_SCALE', 'COGNAC_RR', 'COGNAC_RAIN_FIX') {
        if (Test-Path -LiteralPath "env:$name") { Remove-Item -LiteralPath "env:$name" }
    }
    $settingsFile = Join-Path $env:COGNAC_DATA_DIR "$titleId\settings.ini"
    if ($CognacMode -and -not $WarmCache) {
        # Written anew at each start, as the stable package writes its settings-ab.ini: the profile's preset, then
        # the switches above, then your own lines (user-settings.ini beside cognac-settings.json; the last line of
        # a key wins in this runtime). What F10 changes in the game holds until the next start.
        $lines = New-Object System.Collections.Generic.List[string]
        $lines.Add("; Written by bin\launch.ps1 at each start (profile preset tools\presets\$presetName). Your own lines: user-settings.ini.")
        foreach ($line in ($presetText -split "`r?`n")) { $lines.Add($line) }
        $lines.Add('')
        $lines.Add('[picture]')
        foreach ($key in $fileKeys.Keys) { $lines.Add("$key = $($fileKeys[$key])") }
        $userSettings = Join-Path $here 'user-settings.ini'
        if (Test-Path -LiteralPath $userSettings -PathType Leaf) {
            $lines.Add('')
            $lines.Add('; user-settings.ini')
            foreach ($line in [IO.File]::ReadAllLines($userSettings)) { $lines.Add($line) }
        }
        New-Item -ItemType Directory -Force (Split-Path -Parent $settingsFile) | Out-Null
        [IO.File]::WriteAllText($settingsFile, (($lines -join "`r`n") + "`r`n"), $utf8)
        Write-Host "settings: $settingsFile ($(($fileKeys.Keys | ForEach-Object { "$_=$($fileKeys[$_])" }) -join ', '))"
    } elseif (-not $WarmCache) {
        $asked = @($fileKeys.Keys | Where-Object { $fileKeys[$_] -ceq 'on' })
        if ($asked.Count) { Write-Warning "without -CognacMode settings.ini is not written: $($asked -join ', ') must be set there by hand ($settingsFile)" }
    }

    if ($setHere.Count) { Write-Host "for this start only: $($setHere -join ' ')" }
    if ($Label -and $Label -notmatch '^[A-Za-z0-9_.-]{1,40}$') { throw "-Label: letters, digits, _ . - only (at most 40): $Label" }
    $started = Get-Date
    if ($WarmCache) {
        # The runtime's own preparation: it reads the game's files, writes cache\shaders and never starts the title.
        # COGNAC_PREPARE_MODE (from -Set or user.env): fast (translate only), balanced, full (the default, as VODKA's
        # own launcher prepares: every translated shader is also checked against the driver's compiler).
        $prepareMode = "$($env:COGNAC_PREPARE_MODE)".Trim().ToLowerInvariant()
        if ($prepareMode -notin 'fast', 'balanced', 'full') { $prepareMode = 'full' }
        if (Test-Path -LiteralPath 'env:COGNAC_PREPARE_MODE') { Remove-Item -LiteralPath 'env:COGNAC_PREPARE_MODE' }
        $env:RUST_LOG = 'info'
        # No frame is shown: the last session's frames.csv stays as it is.
        Remove-Item -LiteralPath 'env:COGNAC_FRAME_TIMES' -ErrorAction SilentlyContinue
        $args_ = @('prepare-shaders', "`"$gameDir`"", '--prepare-mode', $prepareMode)
    } else {
        $args_ = @('run', "`"$title`"", '--execute')
        if ($SeriesS) { $args_ += @('--console', 'series-s') }
        if ($opt['stream_budget'] -ne 'default') { $args_ += @('--stream-budget', $opt['stream_budget']) }
        $args_ += '--'
        if (-not $Intro) { $args_ += '-skipToIIS' }
    }
    $buildFile = Join-Path $here 'BUILD.txt'
    $buildName = 'Cognac Next'
    if (Test-Path -LiteralPath $buildFile) { $buildName = Get-Content -LiteralPath $buildFile -TotalCount 1 }
    Write-Host "===== $buildName ====="
    if ($WarmCache) {
        Write-Host "preparing shaders of $gameDir ($prepareMode); the title is not started"
    } else {
        Write-Host "game: $title, as an Xbox Series $(if ($SeriesS) { 'S' } else { 'X' })"
        Write-Host "Runtime: $($opt['frame_rate']) frames a second, stream budget $($opt['stream_budget'])$(if ($safe) { ', safe start (experimental features off)' })"
        Write-Host "async compute: $asyncState"
    }
    Write-Host "cache: $($env:COGNAC_CACHE_DIR)"
    Write-Host "data:  $($env:COGNAC_DATA_DIR)"
    Write-Host "log:   $log"
    if ($Launcher) {
        Write-Output "@leonida log=$log"
        if ($WarmCache) { Write-Output '@leonida stage=pipelines' }
    }
    $cognacExe = Join-Path $bin 'Cognac.exe'
    if (-not (Test-Path -LiteralPath $cognacExe -PathType Leaf)) { throw "no $cognacExe" }
    foreach ($need in @('shader-replace'), @('D3D12', 'D3D12Core.dll')) {
        $path = Join-Path $bin ($need -join '\')
        if (-not (Test-Path -LiteralPath $path)) { Write-Warning "bin\$($need -join '\') is not there: the runtime will not start without it (see README.md)" }
    }
    $p = Start-Process -FilePath $cognacExe -ArgumentList $args_ -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $null = $p.Handle
    if ($Launcher -and -not $WarmCache) { Write-Output "@leonida stage=run pid=$($p.Id)" }
    $p.WaitForExit()
    # The program's own lines (its log goes to standard error) after its standard output, byte for byte.
    $errBytes = [IO.File]::ReadAllBytes("$log.err")
    $stream = [IO.File]::Open($log, [IO.FileMode]::Append)
    try { $stream.Write($errBytes, 0, $errBytes.Length) } finally { $stream.Dispose() }
    Remove-Item -LiteralPath "$log.err"
    $exitCode = $p.ExitCode
    if ($WarmCache -and $exitCode -eq 0) {
        # The preparation's own last line says what it did: "prepared     N/M shaders (...)".
        $done = Select-String -LiteralPath $log -Pattern '^prepared\s+\d+/\d+ shaders' | Select-Object -Last 1
        if ($done -and $done.Line -match '^prepared\s+0/0 shaders') {
            Write-Warning "The preparation found no shaders in $gameDir. See prewarm.log."
            $exitCode = 1
        } elseif ($done) {
            Write-Host "Cognac Next shader cache: $($done.Line.Trim())"
            if ($Launcher) { Write-Output '@leonida stage=end verdict=prepared' }
        } else {
            Write-Warning 'The preparation ended without its closing line. See prewarm.log.'
            $exitCode = 1
        }
    }
    Write-Host "exit $exitCode"
    if ($Label) {
        $runDir = Join-Path $logs ('runs\' + $started.ToString('yyyy-MM-dd_HH-mm-ss') + '_' + $Label)
        New-Item -ItemType Directory -Force $runDir | Out-Null
        Copy-Item -LiteralPath $log -Destination $runDir
        if (-not $WarmCache -and (Test-Path -LiteralPath $settingsFile)) { Copy-Item -LiteralPath $settingsFile -Destination $runDir }
        if ($CognacMode) { Copy-Item -LiteralPath $configFile -Destination $runDir }
        if (-not $WarmCache -and (Test-Path -LiteralPath $framesFile) -and (Get-Item -LiteralPath $framesFile).LastWriteTime -ge $started) {
            Copy-Item -LiteralPath $framesFile -Destination $runDir
        }
        $digest = [Security.Cryptography.SHA256]::Create()
        try {
            $stream = [IO.File]::OpenRead($cognacExe)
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
            "runtime  $buildName",
            "exe      $exeHash",
            "started  $($started.ToString('o'))",
            "ended    $((Get-Date).ToString('o'))",
            "exit     $exitCode",
            "set      $($setHere -join ' ')",
            "file     $(($fileKeys.Keys | ForEach-Object { "$_=$($fileKeys[$_])" }) -join ' ')",
            "async    $asyncState",
            "series-s $SeriesS; card times $CardTimes; safe $safe; prepare $([bool]$WarmCache)"
        ) | Set-Content -LiteralPath (Join-Path $runDir 'run.txt') -Encoding ascii
        Write-Host "logs kept in $runDir"
    }
    exit $exitCode
} finally {
    $runtimeLock.Dispose()
}
