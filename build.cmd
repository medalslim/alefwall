@echo off
setlocal EnableExtensions DisableDelayedExpansion
title Build Alefwall
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
set "STEP=finding Rust"
where cargo >nul 2>&1 || goto failed

echo [1/3] Building Alefwall. The first time takes several minutes...
set "STEP=building Alefwall"
cargo build --release --locked -p alefwall || goto failed
if not exist "dist" mkdir "dist"
copy /y "target\release\alefwall.exe" "dist\alefwall.exe" >nul || goto failed
echo.
echo [2/3] Building the emergency reset...
set "STEP=building the emergency reset"
cargo build --release --locked -p alefwall-recovery || goto failed
copy /y "target\release\alefwall-recovery.exe" "alefwall-recovery.exe" >nul || goto failed
echo.
echo [3/3] Building the services, the tray icon and the counting helper, and the folder that Add-Alefwall.cmd copies...
set "STEP=building the services"
cargo build --release --locked -p alefwall-counter -p alefwall-guard -p alefwall-service -p alefwall-tray || goto failed
if not exist "dist\for-program-files" mkdir "dist\for-program-files"
for %%f in (alefwall alefwall-counter alefwall-guard alefwall-recovery alefwall-service alefwall-tray) do copy /y "target\release\%%f.exe" "dist\for-program-files\%%f.exe" >nul || goto failed
copy /y "Reset-Alefwall.cmd" "dist\for-program-files\Reset-Alefwall.cmd" >nul || goto failed
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "$ErrorActionPreference = 'Stop'; cd dist\for-program-files; $lines = Get-ChildItem *.exe, *.cmd | ForEach-Object { (Get-FileHash $_).Hash.ToLower() + ' *' + $_.Name }; [IO.File]::WriteAllLines((Join-Path $PWD 'sha256.txt'), [string[]]$lines)" || goto failed

echo.
echo SUCCESS: Alefwall was built: "%~dp0dist\alefwall.exe"
pause
exit /b 0

:failed
echo.
echo FAILED while %STEP%. The messages above say why.
pause
exit /b 1
