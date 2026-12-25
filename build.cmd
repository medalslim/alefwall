@echo off
setlocal EnableExtensions DisableDelayedExpansion
title Build Alefwall
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
set "STEP=finding Rust"
where cargo >nul 2>&1 || goto failed

echo [1/2] Building Alefwall. The first time takes several minutes...
set "STEP=building Alefwall"
cargo build --release --locked -p alefwall || goto failed
if not exist "dist" mkdir "dist"
copy /y "target\release\alefwall.exe" "dist\alefwall.exe" >nul || goto failed
echo.
echo [2/2] Building the emergency reset...
set "STEP=building the emergency reset"
cargo build --release --locked -p alefwall-recovery || goto failed
copy /y "target\release\alefwall-recovery.exe" "alefwall-recovery.exe" >nul || goto failed

echo.
echo SUCCESS: Alefwall was built: %~dp0dist\alefwall.exe
pause
exit /b 0

:failed
echo.
echo FAILED while %STEP%. The messages above say why.
pause
exit /b 1
