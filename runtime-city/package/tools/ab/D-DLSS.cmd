@echo off
rem DLSS, no ray tracing, no neural rendering
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\..\bin\Compare-RT-NR.ps1" -Case D %*
pause
