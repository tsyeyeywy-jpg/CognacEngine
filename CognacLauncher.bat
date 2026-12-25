@echo off
title Cognac Launcher
rem Opens the Cognac Launcher: a desktop window with a private pipe. --no-window starts a developer HTTP session.
rem It never downloads the game and never changes the game's files. The game is started through the runtime chosen
rem in Settings -> Runtime (see docs\cognac_runtimes.md).
rem Options (passed on to launcher\cognac\server.py): --port N, --no-window, --no-run, --stay, --settings-dir DIR,
rem --runtime PATH (a runtime folder or .exe to add and make active).
setlocal
cd /d "%~dp0"
if /i "%~1"=="--no-window" goto server
if exist "%~dp0launcher\desktop\CognacUI.exe" (
  start "" "%~dp0CognacLauncher.exe" %*
  exit /b
)
if exist "%~dp0launcher\desktop\node_modules\electron\dist\electron.exe" (
  start "" "%~dp0launcher\desktop\node_modules\electron\dist\electron.exe" "%~dp0launcher\desktop" %*
  exit /b
)
if exist "%~dp0launcher\desktop\main.cjs" (
  echo Run npm ci --prefix launcher\desktop and install Electron, or use the portable Cognac Desktop package.
  pause
  exit /b 1
)
:server
set "PY="
rem 1. the Python this package brings (the portable release)
if exist "%~dp0python\python.exe" if /i "%~1"=="--no-window" goto server
if exist "%~dp0launcher\desktop\CognacUI.exe" (
  start "" "%~dp0CognacLauncher.exe" %*
  exit /b
)
if exist "%~dp0launcher\desktop\node_modules\electron\dist\electron.exe" (
  start "" "%~dp0launcher\desktop\node_modules\electron\dist\electron.exe" "%~dp0launcher\desktop" %*
  exit /b
)
if exist "%~dp0launcher\desktop\main.cjs" (
  echo Run npm ci --prefix launcher\desktop and install Electron, or use the portable Cognac Desktop package.
  pause
  exit /b 1
)
:server
set "PY="%~dp0python\python.exe""
rem 2. otherwise a Python 3.12 or newer installed on this PC (a copy of the source repository)
if not defined PY (
  for %%V in (3.14 3.13 3.12 3) do (
    if not defined PY (
      py -%%V -c "import sys; sys.exit(0 if sys.version_info >= (3, 12) else 1)" >nul 2>nul && set "PY=py -%%V"
    )
  )
)
if not defined PY (
  where python >nul 2>nul && (
    python -c "import sys; sys.exit(0 if sys.version_info >= (3, 12) else 1)" >nul 2>nul && set "PY=python"
  )
)
if not defined PY (
  echo This copy has no bundled Python, and no Python 3.12 or newer was found.
  echo Use the portable release ^(Cognac-...-win64-portable.zip^), which brings its own,
  echo or install Python from https://www.python.org/downloads/ .
  pause
  exit /b 1
)
%PY% -X utf8 -I "%~dp0launcher\cognac\server.py" %*
set "RC=%ERRORLEVEL%"
if not "%RC%"=="0" (
  echo.
  echo The launcher ended with exit code %RC%. The lines above say why; see docs\cognac_troubleshooting.md.
  pause
)
exit /b %RC%
