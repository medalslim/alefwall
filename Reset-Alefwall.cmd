@echo off
setlocal EnableExtensions DisableDelayedExpansion
title Alefwall emergency reset
set "SYS=%SystemRoot%\System32"
set "SELF=%~f0"
set "TOOL=%~dp0alefwall-recovery.exe"
set "PROBLEM="

echo Alefwall emergency reset
echo ------------------------
echo This removes only Alefwall's own firewall rules.
echo It does not change Windows Firewall, your VPN or any other program.
echo.

"%SYS%\fltmc.exe" >nul 2>&1
if not errorlevel 1 goto admin
echo Next, Windows asks for permission to run this same file, Reset-Alefwall.cmd,
echo as administrator, because only an administrator can remove firewall rules.
echo Windows may call it "Windows Command Processor". Choose No to change nothing.
echo.
pause
"%SYS%\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "try { Start-Process -FilePath $env:SELF -Verb RunAs -ErrorAction Stop } catch { exit 1 }"
if errorlevel 1 (
  echo.
  echo NOT DONE: approval was not given, so nothing was changed.
  pause
  exit /b 1
)
echo The reset continues in the new window. You can close this one.
exit /b 0

:admin
if exist "%TOOL%" goto services
echo NOT DONE: alefwall-recovery.exe is missing from this folder.
echo Run build.cmd first, then try again. Nothing was changed.
pause
exit /b 1

:services
call :service Alefwall
rem Earlier names of this app. Another program could use them too, so these count
rem only if the service's program is in this folder or our install folder.
call :service PortholeFirewall
call :service Porthole

echo.
"%TOOL%" --remove
if errorlevel 1 set "PROBLEM=1"
echo.
if defined PROBLEM (
  echo NOT FULLY DONE: see the messages above.
  echo Restart your PC and run this file again. If it still fails, keep this text.
  pause
  exit /b 1
)
echo SUCCESS: no Alefwall firewall rules are left.
pause
exit /b 0

rem Turns off one service, but only after checking that it is ours.
:service
set "SERVICE=%~1"
"%TOOL%" --service "%SERVICE%"
set "OWNER=%ERRORLEVEL%"
if "%OWNER%"=="4" (
  echo Service %SERVICE%: not installed, so there is nothing to stop.
  exit /b 0
)
if "%OWNER%"=="5" (
  echo Service %SERVICE%: belongs to another program, so it was left alone.
  exit /b 0
)
if not "%OWNER%"=="0" (
  echo Service %SERVICE%: could not check whose it is, so it was left alone.
  set "PROBLEM=1"
  exit /b 0
)
echo Service %SERVICE%: found. Turning it off...
rem Disable it first, so that Windows does not start it again.
"%SYS%\sc.exe" config "%SERVICE%" start= disabled >nul 2>&1
if errorlevel 1 (
  echo   Could not set the service not to start.
  set "PROBLEM=1"
)
"%SYS%\sc.exe" stop "%SERVICE%" >nul 2>&1
for /l %%i in (1,1,10) do (
  call :state
  call :stopped && goto service_off
  "%SYS%\ping.exe" -n 2 127.0.0.1 >nul
)
rem Still not stopped. End its process, but only one it does not share.
call :state
if "%TYPE%"=="10" if defined SPID if not "%SPID%"=="0" (
  echo   It did not stop by itself. Ending its process...
  "%SYS%\taskkill.exe" /F /PID %SPID% >nul 2>&1
  "%SYS%\ping.exe" -n 3 127.0.0.1 >nul
)
call :state
call :stopped && goto service_off
echo   The service could not be stopped.
set "PROBLEM=1"
exit /b 0
:service_off
echo   The service is stopped.
exit /b 0

rem Reads the type, state and process number. Labels differ between Windows
rem languages, so this counts the lines that have a value after a colon.
:state
set "N=0"
set "TYPE="
set "STATE="
set "SPID="
for /f "tokens=2 delims=:" %%a in ('%SYS%\sc.exe queryex "%SERVICE%"') do (
  set /a N+=1 >nul
  call :field %%a
)
exit /b 0

:field
if "%N%"=="2" set "TYPE=%1"
if "%N%"=="3" set "STATE=%1"
if "%N%"=="8" set "SPID=%1"
exit /b 0

:stopped
if "%STATE%"=="1" exit /b 0
exit /b 1
