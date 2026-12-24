@echo off
title Cognac
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\configure.ps1" %*
pause
