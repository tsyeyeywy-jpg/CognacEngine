@echo off
rem DLSS + neural rendering, no ray tracing
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\..\bin\Compare-RT-NR.ps1" -Case C %*
pause
