@echo off
setlocal EnableExtensions DisableDelayedExpansion
title Test Alefwall
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
set "STEP=finding Rust"
where cargo >nul 2>&1 || goto failed

echo Testing Alefwall and the emergency reset...
set "STEP=testing"
cargo test --release --locked || goto failed
cargo test --release --locked -p alefwall-counter -p alefwall-guard -p alefwall-service -p alefwall-tray --features alefwall-counter/trial,alefwall-guard/trial,alefwall-service/trial,alefwall-tray/trial --target-dir target\counter-trial || goto failed
powershell -NoProfile -ExecutionPolicy Bypass -File tools\test-program-files.ps1 || goto failed

echo.
echo SUCCESS: all tests passed.
pause
exit /b 0

:failed
echo.
echo FAILED while %STEP%. The messages above say why.
pause
exit /b 1
