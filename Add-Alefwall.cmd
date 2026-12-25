@echo off
setlocal EnableExtensions DisableDelayedExpansion
title Add Alefwall
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\program-files.ps1" -Action Add
set "CODE=%ERRORLEVEL%"
pause
exit /b %CODE%
