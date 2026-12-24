@echo off
setlocal EnableExtensions
cd /d "%~dp0"
set "mode=gpu"
set "switches=-CardTimes"
if /i "%~1"=="faults" (
    set "mode=faults"
    set "switches=-Set COGNAC_FAULT_SITES=1"
) else if /i "%~1"=="baseline" (
    set "mode=baseline"
    set "switches="
) else if not "%~1"=="" (
    echo Usage: %~nx0 [baseline ^| faults]
    exit /b 2
)
echo Cognac diagnostics - %mode%
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\launch.ps1" -SeriesS -CognacMode clear -Label audit-%mode% %switches%
set "status=%errorlevel%"
if not "%status%"=="0" goto finish
for /f "delims=" %%D in ('dir /b /ad /o-n "logs\runs\*_audit-%mode%" 2^>nul') do (
    set "run=logs\runs\%%D"
    goto report
)
goto finish
:report
if not exist "%run%\frames.csv" goto finish
python -X utf8 "%~dp0tools\gpu_stats.py" "%run%" > "%run%\gpu-summary.txt"
if not errorlevel 1 type "%run%\gpu-summary.txt"
:finish
pause
exit /b %status%
