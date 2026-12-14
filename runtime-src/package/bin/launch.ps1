# VictoriaEngine City launch entry point. The launcher supplies -GameDirectory.
# The game's folder is read from game-dir.txt (configure.cmd writes it), the frame-rate cap and the
# stream budget from options.ini, both in the package's folder, at each launch. The shader cache, the
# game's saves and settings, and the log stay there too: cache\, data\, logs\play.log (written anew at
# each launch).
# -Set NAME=VALUE[,NAME=VALUE...]: switches for this start only, set after user.env and user.ps1 (so they win),
# never written anywhere: an A/B of one switch without changing user.env. -Label NAME: when the game ends,
# logs\play.log and logs\frames.csv are copied to logs\runs\<start time>_<NAME>\ with run.txt (the exe's SHA-256,
# the switches set here, start and end), so the next start does not overwrite them.
param(
    [switch]$Intro, [switch]$SeriesS, [switch]$CardTimes,
    [string[]]$Set = @(), [string]$Label = '',
    [ValidateSet('clear', 'fast', 'stages')][string]$VictoriaMode,
    [string]$GameDirectory, [switch]$WarmCache, [switch]$Launcher
)
$ErrorActionPreference = 'Stop'
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin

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
Get-ChildItem env:LARP_* | ForEach-Object { Remove-Item "env:$($_.Name)" }
$env:LARP_CACHE_DIR = Join-Path $here 'cache'
$env:LARP_KEEP_DRAWN_PIPELINES = '1'
$env:LARP_KEEP_DRAWN_SIBLINGS = '1'
$env:LARP_KEEP_WORLD_LOAD = '1'
$env:LARP_WARM_MANIFEST = '1'
$env:LARP_DATA_DIR = Join-Path $here 'data'
$env:LARP_FRAME_RATE = $opt['frame_rate']
$env:LARP_DLSS_PATH = Join-Path $bin 'dlss'
$env:LARP_FSR_PATH = Join-Path $bin 'fsr'
$env:LARP_DS_TRIGGERS = '1'
$env:LARP_PROMPTS = 'auto'
$env:LARP_CITY_NATIVE_MATH = '1'
# Optional: uncomment to enable MFGUnlocker (DLSS FG on RTX 30-series) or HDR10 output:
# $env:LARP_MFG_UNLOCKER = '1'
# $env:LARP_HDR = '1'

$logs = Join-Path $here 'logs'
New-Item -ItemType Directory -Force $env:LARP_CACHE_DIR, $env:LARP_DATA_DIR, $logs | Out-Null
# The launcher and the batch files share the same save, logs and cache directories.
$lockPath = Join-Path $logs 'runtime.lock'
try {
    $runtimeLock = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
} catch [IO.IOException] {
    throw "Cannot lock this VictoriaEngine installation. Close its running game or prewarm session ($lockPath)."
}
$log = Join-Path $logs $(if ($WarmCache) { 'prewarm.log' } else { 'play.log' })
$env:LARP_FRAME_TIMES = Join-Path $logs 'frames.csv'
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
                $userName = $Matches[1]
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
        Set-Location -LiteralPath $here
    }
    if ($CardTimes) {
        $env:LARP_CARD_TIMES = '1'
        $env:RUST_LOG = 'info'
    }
    $setHere = @()
    if ($VictoriaMode) {
        # VictoriaEngine diagnostics: retain actual render size and GPU/PSO counters for City runs.
        $env:RUST_LOG = 'info'
        $env:LARP_CACHE_DIR = Join-Path $here 'cache'
        $env:LARP_PIPELINE_CACHE_DIR = Join-Path $env:LARP_CACHE_DIR 'pipelines'
        $env:LARP_DATA_DIR = Join-Path $here 'data'
        $configFile = Join-Path $here 'victoria-settings.json'
        $cfg = Get-Content -Raw -Encoding UTF8 -LiteralPath $configFile | ConvertFrom-Json
        $allowed = @{
            profile='city|classic'; console='series-s|series-x'; output='1600x900|1920x1080|2560x1440|3840x2160'
            scale='0.333|0.375|0.42|0.45|0.5|0.58|0.667|1'; mode='borderless|windowed'; cap='25|30|40|60|120'
            hdr='0|1'; vsync='0|1'; tearing='0|1'; pacing='0|1'; upscaler='dlss|fsr|off'; preset='E|K|L|M'
            sharp='0|0.2|0.3|0.4|0.5|0.6'; fg='off|2x'; af='8x|16x'
            controls='auto|mnk|pad'; prompts='auto|keys|xbox|playstation'; triggers='0|1'; mods='0|1'; intro='0|1'
            mips='512|1024|1536|2048|2560'; warm='0|1'
        }
        foreach ($key in $allowed.Keys) {
            if ($cfg.$key -isnot [string] -or $cfg.$key -cnotin $allowed[$key].Split('|')) { throw "Invalid VictoriaEngine setting: $key" }
        }
        $presetName = if ($cfg.profile -eq 'city') {'settings-city-v2.ini'} else {'settings-city-clear.ini'}
        $preset = Join-Path $here "tools/presets/$presetName"
        $profile = Join-Path $env:LARP_DATA_DIR '7952987A/settings-ab.ini'
        New-Item -ItemType Directory -Force (Split-Path -Parent $profile) | Out-Null
        Copy-Item -LiteralPath $preset -Destination $profile
        $SeriesS = ($cfg.console -eq 'series-s')
        if ($cfg.intro -eq '1') { $Intro = $true }
        $scale = $cfg.scale
        $profileSwitches = @()
        if ($VictoriaMode -eq 'fast') {
            $scale = '0.375'
            if ($cfg.profile -eq 'classic') {
                Add-Content -LiteralPath $profile -Value 'water_reflection_res_x = 256', 'water_reflection_res_y = 128' -Encoding ascii
            }
        } elseif ($VictoriaMode -eq 'stages') {
            $profileSwitches += 'LARP_SUBMIT_STAGES=1'
        }
        # Let the memory manager use distinct render targets when the adapter has room.
        if ($cfg.profile -eq 'city') { Remove-Item Env:LARP_ALIAS_SHARE -ErrorAction SilentlyContinue }
        $env:LARP_MFG_UNLOCKER = '0'
        $opt['frame_rate'] = $cfg.cap
        $profileSwitches += @(
            'LARP_CITY_FPS=ab', "LARP_RESOLUTION=$($cfg.output)", "LARP_UPSCALER=$($cfg.upscaler)",
            "LARP_UPSCALER_SCALE=$scale", "LARP_DLSS_PRESET=$($cfg.preset)", 'LARP_TEXTURE_DETAIL=0',
            "LARP_ANISOTROPY=$($cfg.af)", "LARP_SHARPENING=$($cfg.sharp)", "LARP_FRAME_GENERATION=$($cfg.fg)",
            "LARP_DISPLAY_MODE=$($cfg.mode)", "LARP_FRAME_RATE=$($cfg.cap)", "LARP_KEPT_MIPS_MB=$($cfg.mips)",
            "LARP_WARM_MANIFEST=$($cfg.warm)", "LARP_DS_TRIGGERS=$($cfg.triggers)", "LARP_PROMPTS=$($cfg.prompts)"
        )
        if ($cfg.hdr -eq '1') { $profileSwitches += 'LARP_HDR=1' }
        if ($cfg.controls -ne 'auto') { $profileSwitches += "LARP_CONTROLS=$($cfg.controls)" }
        if ($cfg.mods -eq '0') { $profileSwitches += 'LARP_NO_MODS=1' }
        if ($cfg.fg -eq '2x') { $profileSwitches += 'LARP_FRAME_GENERATOR=fsr' }
        if ($cfg.vsync -eq '1') { $profileSwitches += 'LARP_VSYNC=1' }
        if ($cfg.vsync -eq '1' -or $cfg.tearing -eq '0') { $profileSwitches += 'LARP_NO_TEARING=1' }
        if ($cfg.pacing -eq '1') { $profileSwitches += 'LARP_EVEN_PACING=1' }
        Write-Host "VictoriaEngine $($cfg.profile) | $($cfg.output) x $scale | $($cfg.upscaler) | $($cfg.cap) FPS"
        $Set = $profileSwitches + $Set
    }
    foreach ($item in ($Set | ForEach-Object { $_ -split '[,;]' })) {
        $item = $item.Trim()
        if (-not $item) { continue }
        if ($item -notmatch '^([A-Za-z_][A-Za-z0-9_]*)=(.*)$') { throw "-Set: not NAME=VALUE: $item" }
        if ($Matches[2]) { Set-Item -LiteralPath "env:$($Matches[1])" -Value $Matches[2] }
        elseif (Test-Path -LiteralPath "env:$($Matches[1])") { Remove-Item -LiteralPath "env:$($Matches[1])" }
        $setHere += $item
    }
    if ($WarmCache) {
        $env:LARP_PRELOAD = '1'
        $env:RUST_LOG = 'info'
        Remove-Item Env:LARP_FRAME_TIMES -ErrorAction SilentlyContinue
        $setHere += 'LARP_PRELOAD=1'
    }
    if ($setHere.Count) { Write-Host "for this start only: $($setHere -join ' ')" }
    if ($Label -and $Label -notmatch '^[A-Za-z0-9_.-]{1,40}$') { throw "-Label: letters, digits, _ . - only (at most 40): $Label" }
    $started = Get-Date
    $args_ = @('run', "`"$title`"", '--execute')
    if ($SeriesS) { $args_ += @('--console', 'series-s') }
    if ($opt['stream_budget'] -ne 'default') { $args_ += @('--stream-budget', $opt['stream_budget']) }
    $args_ += '--'
    if (-not $Intro) { $args_ += '-skipToIIS' }
    # Display the build name in the same console used by the batch launchers.
    $buildFile = Join-Path $here 'BUILD.txt'
    $buildName = 'VictoriaEngine'
    if (Test-Path -LiteralPath $buildFile) { $buildName = Get-Content -LiteralPath $buildFile -TotalCount 1 }
    Write-Host "===== $buildName ====="
    Write-Host "game: $title, as an Xbox Series $(if ($SeriesS) { 'S' } else { 'X' })"
    Write-Host "Runtime: $($opt['frame_rate']) frames a second, stream budget $($opt['stream_budget'])"
    Write-Host "cache: $($env:LARP_CACHE_DIR)"
    Write-Host "log:  $log"
    if ($Launcher) {
        Write-Output "@leonida log=$log"
        if ($WarmCache) { Write-Output '@leonida stage=pipelines' }
    }
    $p = Start-Process -FilePath (Join-Path $bin 'VictoriaEngine.exe') -ArgumentList $args_ -NoNewWindow -PassThru `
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
            Write-Host 'VictoriaEngine pipeline cache is ready.'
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
        $exe = Join-Path $bin 'VictoriaEngine.exe'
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
