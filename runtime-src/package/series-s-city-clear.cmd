@echo off
title VictoriaEngine
setlocal EnableExtensions
set "mode=clear"
set "label=ts-city-clear"
set "warm="

if /i "%~1"=="fast" (
    set "mode=fast"
    set "label=ts-city-clear-fast"
) else if /i "%~1"=="stages" (
    set "mode=stages"
    set "label=ts-city-clear-stages"
) else if /i "%~1"=="prewarm" (
    set "warm=-WarmCache"
    set "label=ts-city-clear-prewarm"
) else if not "%~1"=="" (
    echo Usage: %~nx0 [fast ^| stages ^| prewarm]
    exit /b 2
)

powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\launch.ps1" -SeriesS -VictoriaMode %mode% -Label "%label%" %warm%
set "code=%errorlevel%"
pause
exit /b %code%
