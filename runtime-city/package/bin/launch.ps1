# Cognac City launch entry point. The launcher supplies -GameDirectory.
# The game's folder is read from game-dir.txt (configure.cmd writes it), the frame-rate cap, the
# stream budget and the card's memory budget from options.ini, both in the package's folder, at each launch. The shader cache, the
# game's saves and settings, and the log stay there too: cache\, data\, logs\play.log (written anew at
# each launch).
# -Set NAME=VALUE[,NAME=VALUE...]: switches for this start only, set after user.env and user.ps1 (so they win),
# never written anywhere: an A/B of one switch without changing user.env. -Label NAME: when the game ends,
# logs\play.log and logs\frames.csv are copied to logs\runs\<start time>_<NAME>\ with run.txt (the exe's SHA-256,
# the switches set here, start and end), so the next start does not overwrite them.
param(
    [switch]$Intro, [switch]$SeriesS, [switch]$CardTimes, [switch]$PS5Pro1080, [switch]$RTX3060RT,
    [ValidateSet('Balanced', 'QualityRT')][string]$RTX3060Optimized,
    [ValidateSet('Stable25', 'Stable20', 'Quality', 'Performance', 'Smooth40', 'Smooth60')][string]$City, [switch]$DLSS5,
    [string[]]$Set = @(), [string]$Label = '',
    [ValidateSet('clear', 'fast', 'stages')][string]$CognacMode,
    [string]$GameDirectory, [switch]$WarmCache, [switch]$Launcher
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
        Rename-Item -LiteralPath $former -NewName ($pair[0] + '.old')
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
$opt = @{ frame_rate = '60'; stream_budget = 'default'; card_budget = 'default' }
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
if ($opt['frame_rate'] -notin '20', '25', '30', '40', '60', '120', '240') {
    throw "${ini}: frame_rate is 20, 25, 30, 40, 60, 120 or 240 (no limit), not $($opt['frame_rate'])"
}
if ($opt['stream_budget'] -notmatch '^(default|[1-9][0-9]{0,6})$') {
    throw "${ini}: stream_budget is default or a number of MB (as 2000), not $($opt['stream_budget'])"
}
if ($opt['card_budget'] -notmatch '^(default|[1-9][0-9]{0,6})$') {
    throw "${ini}: card_budget is default or a number of MB (as 7168), not $($opt['card_budget'])"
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
# A frame of a quarter second and more says in data\stalls.log what the layer's threads waited for (64 a run at most).
$env:COGNAC_HITCH_MS = '250'
# DLSS FG is selected in Components. Optional HDR10 output:
# $env:COGNAC_HDR = '1'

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
    # A launcher invocation without a mode used to silently bypass all City
    # settings, including output size, the upscaler, VRAM policy and safe FG defaults.
    if ($PS5Pro1080) {
        if ($SeriesS) { throw 'PS5 Pro uses the Series X runtime. Remove -SeriesS.' }
        $CognacMode = 'clear'
    }
    if ($RTX3060RT) {
        if ($SeriesS -or $PS5Pro1080) { throw 'RTX 3060 - 1440p RT uses the Series X runtime. Remove -SeriesS and -PS5Pro1080.' }
        $CognacMode = 'clear'
    }
    if ($RTX3060Optimized) {
        if ($SeriesS -or $PS5Pro1080 -or $RTX3060RT) { throw 'RTX 3060 Optimized 1440p uses the Series X runtime. Remove -SeriesS, -PS5Pro1080 and -RTX3060RT.' }
        $CognacMode = 'clear'
    }
    if ($DLSS5 -and -not $City) { throw '-DLSS5 goes with -City: the other profiles have their own setting for it.' }
    if ($City) {
        if ($SeriesS -or $PS5Pro1080 -or $RTX3060RT -or $RTX3060Optimized) { throw 'The city profiles use the Series X runtime. Remove -SeriesS, -PS5Pro1080, -RTX3060RT and -RTX3060Optimized.' }
        $CognacMode = 'clear'
    }
    if ($Launcher -and -not $CognacMode) { $CognacMode = 'clear' }
    $setHere = @()
    if ($CognacMode) {
        # Cognac diagnostics: retain actual render size and GPU/PSO counters for City runs.
        $env:RUST_LOG = 'info'
        $env:COGNAC_CACHE_DIR = Join-Path $here 'cache'
        $env:COGNAC_PIPELINE_CACHE_DIR = Join-Path $env:COGNAC_CACHE_DIR 'pipelines'
        $env:COGNAC_DATA_DIR = Join-Path $here 'data'
        $configFile = Join-Path $here 'cognac-settings.json'
        $cfg = Get-Content -Raw -Encoding UTF8 -LiteralPath $configFile | ConvertFrom-Json
        # One run only. Never serialize these overrides to cognac-settings.json.
        if ($PS5Pro1080) {
            $once = @{console='ps5-pro'; profile='series-x-performance'; output='1920x1080'
                scale='0.667'; upscaler='dlss'; preset='K'; sharp='0'; fg='off'; af='16x'
                pacing='1'; cap='60'; texture_detail='0'; reflex='boost'; mips='1024'}
            foreach ($key in $once.Keys) {
                Add-Member -InputObject $cfg -NotePropertyName $key -NotePropertyValue $once[$key] -Force
            }
        }
        # The same values as the launcher sets with this profile (backend/runtimes.py _VE_PROFILE_SETS).
        if ($RTX3060RT) {
            $once = @{console='series-x'; profile='rtx3060-1440p-rt'; output='2560x1440'
                scale='0.60'; upscaler='dlss'; preset='K'; neural='1'; neural_scale='25'; sharp='0'; fg='off'; af='16x'
                pacing='1'; cap='25'; texture_detail='0'; reflex='boost'; mips='512'}
            foreach ($key in $once.Keys) {
                Add-Member -InputObject $cfg -NotePropertyName $key -NotePropertyValue $once[$key] -Force
            }
        }
        if ($RTX3060Optimized) {
            $once = @{console='series-x'; profile='rtx3060-1440p'; output='2560x1440'
                scale='0.60'; upscaler='dlss'; preset='K'; neural='0'; neural_scale='25'; sharp='0.4'; fg='off'; af='16x'
                pacing='1'; cap='30'; texture_detail='0'; reflex='boost'; mips='512'}
            if ($RTX3060Optimized -eq 'QualityRT') { $once.profile = 'rtx3060-1440p-quality' }
            foreach ($key in $once.Keys) {
                Add-Member -InputObject $cfg -NotePropertyName $key -NotePropertyValue $once[$key] -Force
            }
        }
        # RTX 3060 - City ...: what they differ in here; the title's options are in the file of each.
        if ($City) {
            $own = @{
                Stable25    = @{profile='city-stable-25'; scale='0.60'; cap='25'; sharp='0.5'; af='16x'; fg='off'; reflex='on'}
                Stable20    = @{profile='city-stable-20'; scale='0.60'; cap='20'; sharp='0.4'; af='16x'; fg='off'}
                Quality     = @{profile='city-quality'; scale='0.667'; cap='25'; sharp='0.3'; af='16x'; fg='off'}
                Performance = @{profile='city-performance'; scale='0.5'; cap='30'; sharp='0.4'; af='8x'; fg='off'}
                Smooth40    = @{profile='city-smooth-40'; scale='0.5'; cap='20'; sharp='0.4'; af='16x'; fg='2x'}
                Smooth60    = @{profile='city-smooth-60'; scale='0.5'; cap='20'; sharp='0.4'; af='16x'; fg='3x'}
            }[$City]
            $once = @{console='series-x'; output='2560x1440'; upscaler='dlss'; preset='M'; neural='0'; frame_warp='0'
                pacing='1'; texture_detail='0'; reflex='boost'; mips='1024'; fg_gen='auto'}
            foreach ($key in $own.Keys) { $once[$key] = $own[$key] }
            # M, the clean model, since 1.4.3.1. K stays where it was picked in F10, which writes dlss_model as well: a K
            # in preset alone may be an older profile's.
            if ($cfg.preset -ceq 'K' -and $cfg.PSObject.Properties['dlss_model'] -and $cfg.dlss_model -ceq 'K') { $once.preset = 'K' }
            # DLSS 5 made ready on the loading screen; picked in F10 while driving it stops the picture for a third of a second.
            if ($DLSS5) { $once.neural = '1' }
            foreach ($key in $once.Keys) {
                Add-Member -InputObject $cfg -NotePropertyName $key -NotePropertyValue $once[$key] -Force
            }
        }
        $pro = $cfg.console -ceq 'ps5-pro'
        # Console details are independent of render scale and display settings.
        $SeriesS = $cfg.console -ceq 'series-s'
        $consoleDetails = $cfg.profile -ceq 'console'
        $profileName = if ($pro) { 'PS5-Pro' } elseif ($consoleDetails) { $cfg.console } else { $cfg.profile }
        # Compact selects the new F10 panel. Preserve explicit wide mode.
        $env:COGNAC_MENU_LAYOUT = if ($cfg.PSObject.Properties['menu_layout'] -and $cfg.menu_layout -ceq 'wide') { 'wide' } else { 'compact' }
        $allowed = @{
            profile='console|series-x-performance|1440p-balanced|1440p-quality|rtx3060-1440p-rt|rtx3060-1440p|rtx3060-1440p-quality|city-stable-20|city-quality|city-performance|city-smooth-40|city-smooth-60|city-stable-25|street|metro|clear|quality|balanced|performance|stable25|city|classic'; console='series-s|series-x|ps5-pro'; output='1600x900|1920x1080|2560x1440|3840x2160'
            scale='0.333|0.375|0.42|0.45|0.5|0.58|0.60|0.667|0.75|1'; mode='borderless|windowed'; cap='20|25|30|40|60|120|240'
            hdr='0|1'; vsync='0|1'; tearing='0|1'; pacing='0|1'; upscaler='dlss|fsr|off'; preset='E|K|L|M'
            sharp='0|0.2|0.3|0.4|0.5|0.6'; fg='off|2x|3x|4x|5x|6x'; af='8x|16x'
            controls='auto|mnk|pad'; prompts='auto|keys|xbox|playstation'; triggers='0|1'; mods='0|1'; intro='0|1'
            mips='256|512|1024|1536|2048|2560'; warm='0|1'
        }
        $nativeSeriesX1440 = -not $pro -and -not $SeriesS -and $cfg.profile -eq 'series-x-performance' -and $cfg.output -eq '2560x1440'
        if ($nativeSeriesX1440 -and $cfg.PSObject.Properties['scale']) { $cfg.scale = '1' }
        foreach ($key in $allowed.Keys) {
            if ($cfg.$key -isnot [string] -or $cfg.$key -cnotin $allowed[$key].Split('|')) { throw "Invalid Cognac setting: $key" }
        }
        # The game options of a profile (tools/presets): settings-city-clear.ini keeps the title's own water,
        # particle and lighting quality, mirrors medium (Quality, and the older "classic"); settings-city-v2.ini
        # lowers those for frame time and keeps full textures (City Clear, Balanced, Performance, Stable 25, City).
        # The render scale, frame cap and pacing come from cognac-settings.json (the launcher sets them with a profile).
        $cityPreset = $cfg.profile -notin @('quality', 'classic')
        # 1.4.0.8: a profile of its own file each. Series X Performance, 1440p Balanced and 1440p Quality share the
        # full stream pool and the card budget below.
        # 1.4.2.1: RTX 3060 - 1440p RT, ray tracing on, 1536x864 into 2560x1440, aimed at 25 frames a second.
        $rayTraced = -not $pro -and -not $SeriesS -and $cfg.profile -ceq 'rtx3060-1440p-rt'
        # 1.4.2.2: RTX 3060 Optimized 1440p (Balanced) and its Quality RT mode: the same picture size, aimed at 30, no
        # neural rendering, the title's options as picked whatever the pace.
        $optimized = -not $pro -and -not $SeriesS -and $cfg.profile -cin @('rtx3060-1440p', 'rtx3060-1440p-quality')
        # 1.4.2.5: the city profiles, held to 50 ms a frame (Performance and Stable 25: 40) by steps of the options (larp-gpu frame.rs).
        $cityHeld = -not $pro -and -not $SeriesS -and $cfg.profile -clike 'city-*'
        $ownPreset = $cfg.profile -clike 'city-*' -or $cfg.profile -cin @('series-x-performance',
            '1440p-balanced', '1440p-quality', 'rtx3060-1440p-rt', 'rtx3060-1440p', 'rtx3060-1440p-quality')
        $presetName = if ($pro) {
            'settings-ps5-pro.ini'
        } elseif ($SeriesS -and ($consoleDetails -or $ownPreset)) {
            'settings-city-clear.ini'
        } elseif ($consoleDetails) {
            'settings-series-x-performance.ini'
        } elseif ($ownPreset) {
            "settings-$($cfg.profile).ini"
        } elseif ($cfg.profile -eq 'street') {
            'settings-street.ini'
        } elseif ($cfg.profile -eq 'metro') {
            'settings-metro.ini'
        } elseif ($cityPreset) {
            'settings-city-v2.ini'
        } else {
            'settings-city-clear.ini'
        }
        $preset = Join-Path $here "tools/presets/$presetName"
        $profile = Join-Path $env:COGNAC_DATA_DIR '7952987A/settings-ab.ini'
        New-Item -ItemType Directory -Force (Split-Path -Parent $profile) | Out-Null
        Copy-Item -LiteralPath $preset -Destination $profile
        if ($cfg.intro -eq '1') { $Intro = $true }
        $scale = $cfg.scale
        $textureDetail = if ($cfg.profile -eq 'street') { '1' } else { '0' }
        if ($cfg.texture_detail -cin @('0','1','2')) { $textureDetail = $cfg.texture_detail }
        if ($consoleDetails -or $pro -or $ownPreset -or $cfg.profile -eq 'street') {
            # 2026-12-21: a 2200 MB stream pool (the title's own is 3977 MB) refused tens of millions
            # of loads a minute: textures jumped between detail levels (flicker), the title's thread
            # spun on the retries and its prestream deadlock check ended
            # the game. The title's own pool stays; the card budget leaves room for it.
            # Default follows DXGI in cardmem. An explicit local ceiling still wins.
            # The city profiles leave it to the runtime: the 8 GB below held a 12 GB card 0.3-0.5 GB over its
            # target for a whole drive, and 350-570 MB of textures were let go and read again every five seconds.
            if (-not $consoleDetails -and -not $pro -and -not $cityHeld -and $cfg.profile -ne 'series-x-performance' -and $opt.card_budget -eq 'default') {
                # 6 GB is what the ray-traced profile aims at; the runtime sizes its heaps and spares by it.
                # The optimized one keeps more of what it has loaded: the card's own budget is 10-11 GB there.
                $opt.card_budget = if ($rayTraced) { '6144' } elseif ($optimized) { '8192' } else { '7168' }
            }
            if ($opt.card_budget -ne 'default') {
                $opt.card_budget = [string][Math]::Min(8192, [Math]::Max(6144, [int]$opt.card_budget))
            }
            if ($opt.stream_budget -ne 'default' -and [int]$opt.stream_budget -lt 3977) { $opt.stream_budget = 'default' }
            # 2026-12-22: STREAM_GIVE_UP=1, STREAM_WARM_MB=256 and WC_WARM_MB=64 are gone from here. They gave
            # the streamed memory back to Windows after each texture, and each reuse took a page fault for every
            # 4 KiB: the stalls of up to 30000 faults a frame. The runtime sizes both by the PC's memory.
        }
        $profileSwitches = @('COGNAC_REQUEST_ULTIMATE=0','COGNAC_REQUEST_VICE_CITY=0','COGNAC_NEURAL_RENDERING=0',
            'COGNAC_FRAME_WARP=0','COGNAC_FRAME_WARP_SHA256=','COGNAC_FG_BACKEND=','COGNAC_STREAMLINE_VERIFY=1')
        # Keep older settings files valid. A launcher -Set or safe start still takes priority.
        if ($cfg.PSObject.Properties['reflex'] -and $cfg.reflex -cin @('off','on','boost')) {
            $profileSwitches += "COGNAC_REFLEX=$($cfg.reflex)"
        }
        if ($cfg.PSObject.Properties['neural'] -and $cfg.neural -ceq '1' -and $cfg.upscaler -ceq 'dlss') {
            $profileSwitches += 'COGNAC_NEURAL_RENDERING=1'
        }
        # Also with DLSS 5 off: since 1.4.2.6 F10 can start it in the running game, with this picture size.
        $neuralScale = if ($cfg.PSObject.Properties['neural_scale'] -and $cfg.neural_scale -cin @('25','50','75','100')) { $cfg.neural_scale } else { '25' }
        $profileSwitches += "COGNAC_NEURAL_SCALE=$neuralScale"
        if ($optimized -or $cityHeld) {
            # The card compares the forms of the few programs that take it 0.5 ms a frame and more, once, and keeps the
            # faster one. COGNAC_AUTO_FORMS=1, as 1.4.2.2 had it, went through the many small ones (0.02 ms a frame gained)
            # and never came to the heaviest. -Set COGNAC_AUTO_FORMS=0 for none.
            # The city profiles run what earlier runs found and try nothing new (1.4.3.0): a trial has the driver compile a
            # large program in play, and the drive of 1.4.2.9 stood for 540 ms while it did.
            $profileSwitches += "COGNAC_AUTO_FORMS=$(if ($cityHeld) { 'kept' } else { 'heavy' })"
            # Every five seconds the log says where the sending of a frame went.
            $profileSwitches += 'COGNAC_SUBMIT_STAGES=1'
            # A run of 1.4.2.3 stood for 16.7 s with an idle card, and the watcher, at 20 s by default, said nothing of it.
            $profileSwitches += 'COGNAC_STALL_S=5'
        }
        if (($optimized -or $cityHeld) -and -not $WarmCache) {
            # Ten seconds of each minute: in which functions the four busiest threads were. samples.txt goes to the run's folder.
            $env:COGNAC_CPU_SAMPLES = Join-Path $logs 'samples.txt'
        }
        if ($consoleDetails -or $pro -or $rayTraced -or $optimized -or $cityHeld -or $cfg.profile -eq 'series-x-performance') {
            # Avoid walking driver mappings and evicting pages needed by the next scene.
            $profileSwitches += 'COGNAC_DRIVER_CACHE_WATCH=0'
            # Keep scheduling room for simulation and streaming on 8C/16T.
            if ([Environment]::ProcessorCount -eq 16 -and -not $env:COGNAC_SUBRENDER_WORKERS) {
                $profileSwitches += 'COGNAC_SUBRENDER_WORKERS=6'
            }
        }
        if (-not $pro -and $cfg.profile -eq 'metro') {
            $profileSwitches += 'COGNAC_CITY_DETAIL=1'
        }
        if ($CognacMode -eq 'fast' -and -not $pro -and -not $nativeSeriesX1440) {
            $scale = '0.375'
            if (-not $cityPreset) {
                Add-Content -LiteralPath $profile -Value 'water_reflection_res_x = 256', 'water_reflection_res_y = 128' -Encoding ascii
            }
        } elseif ($CognacMode -eq 'stages') {
            $profileSwitches += 'COGNAC_SUBMIT_STAGES=1'
        }
        # Let the memory manager use distinct render targets when the adapter has room.
        if ($pro -or $cityPreset) { Remove-Item Env:COGNAC_ALIAS_SHARE -ErrorAction SilentlyContinue }
        $env:COGNAC_MFG_UNLOCKER = '0'
        $opt['frame_rate'] = $cfg.cap
        $profileSwitches += @(
            'COGNAC_CITY_FPS=ab', "COGNAC_RESOLUTION=$($cfg.output)", "COGNAC_UPSCALER=$($cfg.upscaler)",
            "COGNAC_UPSCALER_SCALE=$scale", "COGNAC_DLSS_PRESET=$($cfg.preset)", "COGNAC_TEXTURE_DETAIL=$textureDetail",
            "COGNAC_ANISOTROPY=$($cfg.af)", "COGNAC_SHARPENING=$($cfg.sharp)", "COGNAC_FRAME_GENERATION=$($cfg.fg)",
            "COGNAC_DISPLAY_MODE=$($cfg.mode)", "COGNAC_FRAME_RATE=$($cfg.cap)", "COGNAC_KEPT_MIPS_MB=$($cfg.mips)",
            "COGNAC_WARM_MANIFEST=$($cfg.warm)", "COGNAC_DS_TRIGGERS=$($cfg.triggers)", "COGNAC_PROMPTS=$($cfg.prompts)",
            # What F9 calls the profile. The console beside it is the runtime's own word.
            "COGNAC_PROFILE_NAME=$profileName",
            # 1.4.1.0: a pipeline the driver still makes holds a frame 120 ms at the most, not 0.9 s;
            # its draws are left out until it is there. -Set COGNAC_PIPELINE_CAP=0 waits in full again.
            'COGNAC_PIPELINE_CAP=1'
        )
        if ($cfg.hdr -eq '1') { $profileSwitches += 'COGNAC_HDR=1' }
        if ($cfg.controls -ne 'auto') { $profileSwitches += "COGNAC_CONTROLS=$($cfg.controls)" }
        if ($cfg.mods -eq '0') { $profileSwitches += 'COGNAC_NO_MODS=1' }
        # Only the launcher authorizes third-party components via -Set.
        $generator = if ($cfg.fg -cin @('3x','4x','5x','6x')) { 'mvfg' } else { 'fsr' }
        if ($cfg.fg_gen -ceq 'mvfg') { $generator = 'mvfg' }
        $profileSwitches += "COGNAC_FRAME_GENERATOR=$generator"
        if ($cfg.frame_warp_deg -cmatch '^(?:[1-3]\.[0-9]|4\.0)$') {
            $profileSwitches += "COGNAC_FRAME_WARP_MAX_DEG=$($cfg.frame_warp_deg)"
        }
        if ($cfg.vsync -eq '1') { $profileSwitches += 'COGNAC_VSYNC=1' }
        if ($cfg.vsync -eq '1' -or $cfg.tearing -eq '0') { $profileSwitches += 'COGNAC_NO_TEARING=1' }
        if ($cfg.pacing -eq '1') { $profileSwitches += 'COGNAC_EVEN_PACING=1' }
        Write-Host "Cognac $profileName | $($cfg.output) x $scale | $($cfg.upscaler) | $($cfg.cap) FPS"
        $Set = $profileSwitches + $Set
    }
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
    if ($env:COGNAC_CPU_SAMPLES_SHARE -and -not $env:COGNAC_CPU_SAMPLES -and -not $WarmCache) {
        $env:COGNAC_CPU_SAMPLES = Join-Path $logs 'samples.txt'
    }
    if ($env:COGNAC_SAFE_MODE -eq '1' -or $WarmCache) {
        $env:COGNAC_REQUEST_ULTIMATE = '0'
        $env:COGNAC_REQUEST_VICE_CITY = '0'
    }
    if ($env:COGNAC_SAFE_MODE -eq '1' -or $env:COGNAC_UPSCALER -ne 'dlss' -or $WarmCache) {
        $env:COGNAC_NEURAL_RENDERING = '0'
    }
    if ($CognacMode) {
        if ($env:COGNAC_SAFE_MODE -eq '1' -or $env:COGNAC_UPSCALER -ne 'dlss' -or $WarmCache -or
                $env:COGNAC_FRAME_GENERATION -ne 'off' -or $env:COGNAC_FRAME_WARP_SHA256 -notmatch '^[a-fA-F0-9]{64}$') {
            $env:COGNAC_FRAME_WARP = '0'
        }
        # Use the existing City extension interface. A stale user.env cannot enable an alternate provider.
        Remove-Item Env:COGNAC_MFG_UNLOCKER_DLL -ErrorAction SilentlyContinue
        $ampereRequested = $env:COGNAC_MFG_UNLOCKER -eq '1'
        $env:COGNAC_MFG_UNLOCKER = '0'
        $env:COGNAC_CITY_FRAMES = if ($Launcher -and !$WarmCache -and $env:COGNAC_SAFE_MODE -ne '1') { '1' } else { '0' }
        if ($env:COGNAC_FRAME_GENERATION -cnotin @('off','2x','3x','4x','5x','6x') -or
            $env:COGNAC_FRAME_GENERATOR -cnotin @('fsr','mvfg','dlss') -or $WarmCache -or $env:COGNAC_SAFE_MODE -eq '1') {
            $env:COGNAC_FRAME_GENERATION = 'off'
        }
        if ($env:COGNAC_FRAME_GENERATION -cin @('3x','4x','5x','6x') -and $env:COGNAC_FRAME_GENERATOR -eq 'fsr') {
            $env:COGNAC_FRAME_GENERATOR = 'mvfg'
        }
        if ($env:COGNAC_FRAME_GENERATION -ne 'off' -and $env:COGNAC_FRAME_GENERATOR -eq 'dlss') {
            if ($env:COGNAC_SAFE_MODE -eq '1' -or $WarmCache) {
                $env:COGNAC_FRAME_GENERATION = 'off'
            } else {
                $env:COGNAC_FG_BACKEND = 'streamline'
                $env:COGNAC_STREAMLINE_DIR = Join-Path $bin 'streamline'
                $env:COGNAC_STREAMLINE_VERIFY = '1'
                if ($ampereRequested) {
                    $extension = Join-Path $bin 'mfg/MFGUnlocker.dll'
                    $expectedHash = 'AE31D1D40AD47C017E7A61C94B40EE828475EBC544BF4A84711C70B7FA46DB7C'
                    $checkedHash = ''
                    if (Test-Path -LiteralPath $extension -PathType Leaf) {
                        $digest = [Security.Cryptography.SHA256]::Create()
                        try {
                            $stream = [IO.File]::OpenRead($extension)
                            try { $checkedHash = [BitConverter]::ToString($digest.ComputeHash($stream)).Replace('-', '') }
                            finally { $stream.Dispose() }
                        } catch [IO.IOException] {
                            Write-Warning 'Cannot read RTX 30 compatibility component.'
                        } finally { $digest.Dispose() }
                    }
                    if ($checkedHash -eq $expectedHash) {
                        $env:COGNAC_MFG_UNLOCKER_DLL = $extension
                        $env:COGNAC_MFG_UNLOCKER = '1'
                    } else {
                        $env:COGNAC_FRAME_GENERATION = 'off'
                        Remove-Item Env:COGNAC_FG_BACKEND -ErrorAction SilentlyContinue
                        Write-Warning 'RTX 30 compatibility component missing or changed. Frame generation is off.'
                    }
                }
            }
        }
    }
    if ($WarmCache) {
        $env:COGNAC_PRELOAD = '1'
        $env:RUST_LOG = 'info'
        Remove-Item Env:COGNAC_FRAME_TIMES -ErrorAction SilentlyContinue
        $setHere += 'COGNAC_PRELOAD=1'
    }
    if ($setHere.Count) { Write-Host "for this start only: $($setHere -join ' ')" }
    if ($Label -and $Label -notmatch '^[A-Za-z0-9_.-]{1,40}$') { throw "-Label: letters, digits, _ . - only (at most 40): $Label" }
    $started = Get-Date
    $args_ = @('run', "`"$title`"", '--execute')
    $args_ += @('--console', $(if ($SeriesS) { 'series-s' } else { 'series-x' }))
    if ($opt['stream_budget'] -ne 'default') { $args_ += @('--stream-budget', $opt['stream_budget']) }
    if ($opt['card_budget'] -ne 'default') { $args_ += @('--card-budget', $opt['card_budget']) }
    $args_ += '--'
    if (-not $Intro) { $args_ += '-skipToIIS' }
    # Display the build name in the same console used by the batch launchers.
    $buildFile = Join-Path $here 'BUILD.txt'
    $buildName = 'Cognac'
    if (Test-Path -LiteralPath $buildFile) { $buildName = Get-Content -LiteralPath $buildFile -TotalCount 1 }
    Write-Host "===== $buildName ====="
    Write-Host "game: $title, as an Xbox Series $(if ($SeriesS) { 'S' } else { 'X' })"
    Write-Host "Runtime: $($opt['frame_rate']) frames a second, stream budget $($opt['stream_budget']), card budget $($opt['card_budget'])"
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
        # The driver's shader cache stays on, up to 4 GiB: NVIDIA's pipeline blobs do not carry compiled mesh shaders,
        # and with that cache off (as this script set it before) each was compiled again in play, a freeze of
        # 0.1-4 s. A profile that has it off is asked about once; a refusal is remembered in nv-driver-cache.asked
        # (delete it to be asked again), and the game then keeps those shaders in memory instead.
        $noProfile = $heap -match 'in no profile, shader heap not set'
        $cacheAsked = Join-Path $here 'nv-driver-cache.asked'
        $cacheOff = $heap -match "(?m)^Cognac\.exe: profile .*the driver's own shader cache off" -and
            -not (Test-Path -LiteralPath $cacheAsked)
        if ($noProfile -or $cacheOff) {
            if ($noProfile) {
                Write-Host 'NVIDIA: Cognac.exe has no shader heap profile yet; asking Windows for administrator rights to set 2048 MiB once.'
            } else {
                Write-Host 'NVIDIA: the driver shader cache is off for Cognac.exe, which freezes the game; asking Windows for administrator rights to turn it on once.'
            }
            $nvArgs = 'nv-profile', '--mb', '2048', '--driver-cache', 'on', '--disk-cache-mb', '4096'
            $nvDone = $false
            try {
                $nv = Start-Process -FilePath $cognacExe -ArgumentList $nvArgs -Verb RunAs -Wait -PassThru
                Write-Host "nv-profile exit $($nv.ExitCode)"
                $nvDone = $nv.ExitCode -eq 0
            } catch {
                Write-Warning "NVIDIA profile not set ($($_.Exception.Message)). In an administrator PowerShell: & '$cognacExe' $($nvArgs -join ' ')"
            }
            if ($cacheOff -and -not $nvDone) { New-Item -ItemType File -Force -Path $cacheAsked | Out-Null }
        }
    }
    $p = Start-Process -FilePath $cognacExe -ArgumentList $args_ -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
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
        $framesFile = Join-Path $logs 'frames.csv'
        if (-not $WarmCache -and (Test-Path -LiteralPath $framesFile) -and (Get-Item -LiteralPath $framesFile).LastWriteTime -ge $started) {
            Copy-Item -LiteralPath $framesFile -Destination $runDir
        }
        $samplesFile = Join-Path $logs 'samples.txt'
        if (-not $WarmCache -and (Test-Path -LiteralPath $samplesFile) -and (Get-Item -LiteralPath $samplesFile).LastWriteTime -ge $started) {
            Copy-Item -LiteralPath $samplesFile -Destination $runDir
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
        ) | Set-Content -LiteralPath (Join-Path $runDir 'run.txt') -Encoding ascii
        Write-Host "logs kept in $runDir"
    }
    exit $exitCode
} finally {
    $runtimeLock.Dispose()
}
