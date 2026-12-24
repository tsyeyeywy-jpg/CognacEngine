@echo off
setlocal
title LarpCity - Series X (Keyboard + Mouse)
set "COGNAC_ROOT=%~dp0"
if "%COGNAC_ROOT:~-1%"=="\" set "COGNAC_ROOT=%COGNAC_ROOT:~0,-1%"

if not exist "%COGNAC_ROOT%\game-dir.txt" (
    echo ERROR: game-dir.txt not found!
    echo Please run 1-Select-Game-Folder.bat first to choose your game folder.
    pause
    exit /b 1
)

rem game-dir.txt is UTF-8 (written by 1-Select-Game-Folder.bat): read it with code page 65001, then restore.
set "COGNAC_OLD_CP="
for /f "tokens=2 delims=:." %%c in ('chcp') do set /a "COGNAC_OLD_CP=%%c"
chcp 65001 >nul
set /p "COGNAC_GAME_DIR="<"%COGNAC_ROOT%\game-dir.txt"
if defined COGNAC_OLD_CP chcp %COGNAC_OLD_CP% >nul
set "COGNAC_GAME_DIR=%COGNAC_GAME_DIR:"=%"
if "%COGNAC_GAME_DIR:~-1%"=="\" set "COGNAC_GAME_DIR=%COGNAC_GAME_DIR:~0,-1%"
set "COGNAC_GAME_EXE=%COGNAC_GAME_DIR%\game_scarlett_master.exe"

if not exist "%COGNAC_GAME_EXE%" (
    echo ERROR: game_scarlett_master.exe not found at:
    echo   %COGNAC_GAME_EXE%
    echo Please re-run 1-Select-Game-Folder.bat and pick the correct folder.
    pause
    exit /b 1
)

if not exist "%COGNAC_ROOT%\cache" mkdir "%COGNAC_ROOT%\cache"
if not exist "%COGNAC_ROOT%\data" mkdir "%COGNAC_ROOT%\data"
if not exist "%COGNAC_ROOT%\logs" mkdir "%COGNAC_ROOT%\logs"
if not exist "%COGNAC_ROOT%\mods" mkdir "%COGNAC_ROOT%\mods"

set "COGNAC_CACHE_DIR=%COGNAC_ROOT%\cache"
set "COGNAC_DATA_DIR=%COGNAC_ROOT%\data"
set "COGNAC_DLSS_PATH=%COGNAC_ROOT%\bin\dlss"
set "COGNAC_FSR_PATH=%COGNAC_ROOT%\bin\fsr"
set "COGNAC_SHADER_REPLACE=%COGNAC_ROOT%\bin\shader-replace"
set "COGNAC_CONTROLS=mnk"
set "COGNAC_CONTROLS_INI=%COGNAC_ROOT%\controls.ini"
set "COGNAC_PROMPTS=keys"
set "COGNAC_MOUSE_CAMERA=direct"
set "COGNAC_KEYBOARD_DRIVING=1"
set "COGNAC_VEHICLE_AUTO_CENTER=0"
set "COGNAC_DISPLAY_MODE=borderless"
set "COGNAC_PRELOAD_THREADS=high"

echo Starting Larp (Series X, Keyboard + Mouse)...
echo Game:     %COGNAC_GAME_DIR%
echo Mode:     Keyboard + Mouse (PC key prompts, direct 1:1 mouse, keyboard driving)
echo Data:     %COGNAC_DATA_DIR%
echo Cache:    %COGNAC_CACHE_DIR%
echo In-game:  F10 = Settings, F9 = Overlay, F7 = 1st-Person, Alt+Enter = Fullscreen
echo.

pushd "%COGNAC_ROOT%"
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$log = Join-Path (Join-Path $env:COGNAC_ROOT 'logs') ('larp-seriesx-kbm-{0:yyyyMMdd-HHmmss}.log' -f (Get-Date)); Write-Host ('Log: ' + $log); & (Join-Path $env:COGNAC_ROOT 'bin\Cognac.exe') run $env:COGNAC_GAME_EXE --console series-x --execute 2>&1 | Tee-Object -LiteralPath $log; exit $LASTEXITCODE"
set "RC=%ERRORLEVEL%"
popd
if not "%RC%"=="0" (
    echo.
    echo Larp ended with code %RC%. Bundling the logs for a bug report:
    "%COGNAC_ROOT%\bin\Cognac.exe" zip-logs
    echo Attach the zip named above to your report. Review it for personal information first.
    pause
)
exit /b %RC%