@echo off
rem DLSS + ray tracing + neural rendering
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\..\bin\Compare-RT-NR.ps1" -Case A %*
pause
