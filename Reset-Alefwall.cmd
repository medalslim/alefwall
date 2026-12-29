@echo off
setlocal EnableExtensions DisableDelayedExpansion
title Alefwall emergency reset
rem cmd.exe itself says where Windows is, and a person's settings for .NET are left out.
set "__APPDIR__="
set "ComSpec=%__APPDIR__%cmd.exe"
for %%p in (COR_ COMPLUS_ DOTNET_) do for /f "delims==" %%v in ('set %%p 2^>nul') do set "%%v="
set "SYS=%__APPDIR__:~0,-1%"
set "ComSpec=%SYS%\cmd.exe"
set "SystemRoot=%SYS:~0,-9%"
set "windir=%SystemRoot%"
set "PSModulePath=%SYS%\WindowsPowerShell\v1.0\Modules"
set "SELF=%~f0"
set "TOOL=%~dp0alefwall-recovery.exe"
set "GUARD=%~dp0alefwall-guard.exe"
set "PROBLEM="
set "FOUND="
set "SAFE=%ProgramFiles%\Alefwall"
set "RUN=%SELF%"

echo Alefwall emergency reset
echo ------------------------
echo This stops Alefwall's services and removes only Alefwall's own firewall rules.
echo In Windows Firewall it only turns on again what Alefwall turned off there.
echo It does not change your VPN or any other program.
echo.
call :protected
if errorlevel 1 (
  echo There is no protected copy of Alefwall that is new enough, so this uses the files in this folder.
) else (
  set "RUN=%SAFE%\Reset-Alefwall.cmd"
  set "TOOL=%SAFE%\alefwall-recovery.exe"
  set "GUARD=%SAFE%\alefwall-guard.exe"
  echo This uses the protected copy in %SAFE%.
)
echo.

"%SYS%\fltmc.exe" >nul 2>&1
if not errorlevel 1 goto admin
echo Next, Windows asks for permission to run this as administrator:
echo   %RUN%
echo Only an administrator can remove firewall rules.
echo Windows may call it "Windows Command Processor". Choose No to change nothing.
echo.
pause
"%SYS%\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "try { Start-Process -FilePath ($env:SYS + '\cmd.exe') -ArgumentList ('/d /s /c \"\"' + $env:RUN + '\"\"') -Verb RunAs -ErrorAction Stop } catch { exit 1 }"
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
rem The guard first. It is the one that blocks.
call :service AlefwallGuard
call :service Alefwall
rem Earlier names of this app. Another program could use them too, so these count
rem only if the service's program is in this folder or our install folder.
call :service PortholeFirewall
call :service Porthole

echo.
rem A tool from before the service that blocks can still remove the rules.
set "ACTION=--reset"
"%TOOL%" --knows AlefwallGuard >nul 2>&1
if not "%ERRORLEVEL%"=="0" (
  set "ACTION=--remove"
  set "PROBLEM=1"
  echo The alefwall-recovery.exe in this folder is too old to stop blocking for good.
  echo Run build.cmd to get a new one.
)
"%TOOL%" %ACTION%
rem Not "errorlevel 1", because a crash has a number below zero.
if not "%ERRORLEVEL%"=="0" set "PROBLEM=1"
call :devices
echo.
if defined PROBLEM (
  echo NOT FULLY DONE: see the messages above.
  echo Restart your PC and run this file again. If it still fails, keep this text.
  pause
  exit /b 1
)
echo SUCCESS: no Alefwall firewall rules are left.
if defined FOUND echo To use Alefwall again, run Add-Alefwall.cmd.
pause
exit /b 0

rem Rules of Windows Firewall that a person had Alefwall turn off for an app.
rem Nothing here can spoil the reset, which is done by now. 12 means none.
:devices
if not exist "%GUARD%" exit /b 0
"%GUARD%" --allow-all-devices >nul 2>&1
if "%ERRORLEVEL%"=="12" exit /b 0
if "%ERRORLEVEL%"=="0" (
  echo Windows Firewall: other devices may connect again where Alefwall had stopped them.
  exit /b 0
)
echo Windows Firewall: rules that Alefwall turned off there may still be off.
echo That blocks nothing you do on this PC. To change it, open Alefwall, Settings.
exit /b 0

rem Whether Program Files holds a copy that works and that only Windows and
rem administrators can change. Anything unclear counts as no, and the reset
rem then goes on with the files in this folder.
:protected
set "CHECK=$ErrorActionPreference = 'Stop'; try { $safe = [IO.Path]::Combine([Environment]::GetFolderPath('ProgramFiles'), 'Alefwall');"
set "CHECK=%CHECK% if ($safe -ne $env:SAFE) { exit 1 }"
set "CHECK=%CHECK% $trusted = 'S-1-5-18', 'S-1-5-32-544', 'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464';"
set "CHECK=%CHECK% foreach ($one in $safe, ($safe + '\Reset-Alefwall.cmd'), ($safe + '\alefwall-recovery.exe'), ($safe + '\alefwall-guard.exe')) {"
set "CHECK=%CHECK%   if (([int][IO.File]::GetAttributes($one) -band 0x400) -ne 0) { exit 1 }"
set "CHECK=%CHECK%   $rights = if ($one -eq $safe) { [IO.Directory]::GetAccessControl($one) } else { [IO.File]::GetAccessControl($one) };"
set "CHECK=%CHECK%   $sid = [Security.Principal.SecurityIdentifier];"
set "CHECK=%CHECK%   if ($trusted -notcontains $rights.GetOwner($sid).Value) { exit 1 }"
set "CHECK=%CHECK%   foreach ($rule in $rights.GetAccessRules($true, $true, $sid)) {"
set "CHECK=%CHECK%     if ([int]$rule.AccessControlType -eq 0 -and ([int]$rule.PropagationFlags -band 2) -eq 0 -and ([int]$rule.FileSystemRights -band 0x500D0156) -ne 0 -and $trusted -notcontains $rule.IdentityReference.Value) { exit 1 } } }"
set "CHECK=%CHECK% exit 0 } catch { exit 1 }"
"%SYS%\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "& ([scriptblock]::Create($env:CHECK))" >nul 2>&1
if not "%ERRORLEVEL%"=="0" exit /b 1
rem Whether it runs at all, and is new enough to know the service that blocks.
rem An older one would leave that service running.
"%SAFE%\alefwall-recovery.exe" --knows AlefwallGuard >nul 2>&1
if "%ERRORLEVEL%"=="0" exit /b 0
exit /b 1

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
set "FOUND=1"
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
rem What it listened to stays behind if its process had to be ended.
if /i "%SERVICE%"=="Alefwall" "%SYS%\logman.exe" stop "Alefwall watcher" -ets >nul 2>&1
echo   The service is stopped, and will not start with Windows.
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
