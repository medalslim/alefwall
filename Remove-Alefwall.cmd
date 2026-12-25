@echo off
setlocal EnableExtensions DisableDelayedExpansion
title Remove Alefwall
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\program-files.ps1" -Action Remove
set "CODE=%ERRORLEVEL%"
pause
exit /b %CODE%
