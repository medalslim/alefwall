<# Before and after: a practice copy is added, used and removed with its history, and then
nothing of it may be left. No administrator rights and no window on the screen. Three things
need an administrator, so this test can't make them: the service in Windows' list, the event
session and the folder in ProgramData. "-Look" shows what the installed copy has now. #>
param([switch]$Look)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'program-files.ps1')
$root = Split-Path $PSScriptRoot
$start = 'Software\Microsoft\Windows\CurrentVersion'
$menus = 'Programs', 'CommonPrograms', 'Desktop', 'CommonDesktopDirectory', 'Startup', 'CommonStartup' | ForEach-Object { Join-Path ([Environment]::GetFolderPath($_)) 'Alefwall.lnk' }
$menus = @($menus) + (Get-ResetLink)
$real = @{
    Service = $ServiceName, $GuardName; Folder = Get-Folder; Histories = Join-Path $env:ProgramData 'Alefwall'; Settings = Join-Path $env:LOCALAPPDATA 'Alefwall'
    Start = $start; Sessions = $Sessions; Shortcuts = $menus; Programs = 'alefwall', 'alefwall-service', 'alefwall-guard', 'alefwall-tray', 'alefwall-counter'; Pipe = 'Alefwall', 'AlefwallGuard'
}
if ($Look) { $found = @(Get-Traces $real); if ($found) { $found } else { 'Nothing of Alefwall is on this PC.' }; exit 0 }

$bad = 0
function Check([string]$What, $Got, $Want) { if ("$Got" -ceq "$Want") { "ok    $What" } else { $script:bad++; "WRONG ${What}: got '$Got', want '$Want'" } }
$folder = "$root\target\removal-$PID"; $from = "$folder\from"; $to = "$folder\Practice\Alefwall"; $pipe = "alefwall-removal-$PID"
$key = "Software\Alefwall removal $PID"
$mine = @{
    Service = "Alefwall removal $PID"; Folder = $to; Histories = "$folder\ProgramData\data"; Settings = "$folder\LocalAppData\Alefwall"
    Start = $key; Sessions = "Alefwall removal $PID"; Shortcuts = $menus -replace '(Reset )?Alefwall\.lnk$', "Alefwall removal $PID.lnk"; Programs = $real.Programs; Pipe = $pipe
}
function Get-Around { (@([IO.Directory]::GetFileSystemEntries("$folder\Practice")) + @([IO.Directory]::GetFileSystemEntries("$folder\ProgramData")) + @([IO.Directory]::GetFileSystemEntries("$folder\LocalAppData")) | ForEach-Object { [IO.Path]::GetFileName($_) }) -join ',' }
function Run([string]$What) { [void](& "$System\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\program-files.ps1" -Action $What -Target $to -From $from); $LASTEXITCODE }
$service = $null; $before = @(Get-Traces $real) -join ', '
try {
    foreach ($one in $from, "$folder\Practice", "$folder\ProgramData", $mine.Settings) { [void][IO.Directory]::CreateDirectory($one) }
    [IO.Directory]::Delete($mine.Settings)
    Check 'before: nothing' "$(@(Get-Traces $mine) -join ', ')" ''
    foreach ($name in $Files | Where-Object { $_ -ne 'sha256.txt' }) {
        $built = @("$root\target\counter-trial\release\$name", "$root\target\trial\release\$name") | Where-Object { Test-Path $_ } | Select-Object -First 1
        if ($built) { Copy-Item $built $from } else { [IO.File]::WriteAllText("$from\$name", 'a stand-in') }
    }
    $lines = foreach ($name in $Files | Where-Object { $_ -ne 'sha256.txt' }) { "$((Get-Hash "$from\$name").ToLower()) *$name" }
    [IO.File]::WriteAllLines("$from\sha256.txt", [string[]]$lines)
    Check 'added' (Run Add) 0

    # The service watches made-up traffic, the window asks it and keeps its own files.
    $how = [Diagnostics.ProcessStartInfo]::new("$to\alefwall-service.exe", "--practice `"$to`" $pipe")
    $how.UseShellExecute = $false; $how.CreateNoWindow = $true; $how.RedirectStandardInput = $true
    $service = [Diagnostics.Process]::Start($how); Start-Sleep -Milliseconds 700
    [void][IO.Directory]::CreateDirectory($mine.Settings)
    $env:ALEFWALL_TRIAL = 'look'; $env:ALEFWALL_TRIAL_DIR = $mine.Settings; $env:ALEFWALL_TRIAL_LOOKS = 5; $env:ALEFWALL_TRIAL_SERVICE = "$to|$pipe"
    $one = Start-Process "$to\alefwall.exe" -PassThru -WindowStyle Hidden
    if (-not $one.WaitForExit(40000)) { $one.Kill(); throw 'the window code took too long' }
    # Its copies that read icons and files end just after it, on a busy PC a bit later.
    for ($i = 0; $i -lt 100 -and (Get-Process alefwall -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$to\*" }); $i++) { Start-Sleep -Milliseconds 100 }
    # What only the test build writes.
    [IO.File]::Delete("$($mine.Settings)\look.txt")
    foreach ($name in $DataFiles) { if (-not (Test-There "$($mine.Settings)\$name")) { [IO.File]::WriteAllText("$($mine.Settings)\$name", 'x') } }
    foreach ($place in 'Run', 'Explorer\StartupApproved\Run') {
        $list = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey("$key\$place")
        if ($place -eq 'Run') { $list.SetValue('Alefwall', "`"$to\$Tray`"") } else { $list.SetValue('Alefwall', [byte[]](3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0), 'Binary') }
        $list.Dispose()
    }
    Check 'in use' (@(Get-Traces $mine) -join ', ') 'program folder, settings in LocalAppData, start entry in Run, start entry in Explorer\StartupApproved\Run, alefwall-service is running, pipe'

    # Windows would stop the service, and the service's own part deletes the histories. Both
    # need an administrator, so here they are done by hand.
    $service.StandardInput.Close(); Check 'the service ends' "$($service.WaitForExit(8000)) $($service.ExitCode)" 'True 0'
    $data = Join-Path $to 'data'
    Check 'it kept a history' (@(Get-ChildItem $data -Recurse -File).Count -gt 0) $true
    [IO.Directory]::Delete($data, $true)
    # With the window open, as it was the first time somebody tried. All on a desktop that is
    # never shown.
    $env:ALEFWALL_TEST_NAME = "-removal$PID"; $env:ALEFWALL_TRIAL = 'idle'; $env:ALEFWALL_TRIAL_SERVICE = $null
    Add-Type -Path "$PSScriptRoot\TestDesktop.cs" -ReferencedAssemblies System.Drawing
    [TestDesktop]::Begin("$root\target\STOP-TESTS", 2, 40)
    [IO.File]::Delete("$($mine.Settings)\window.txt")
    $id = [TestDesktop]::Launch("$to\alefwall.exe"); $window = Get-Process -Id $id; [void]$window.Handle
    for ($i = 0; $i -lt 100 -and [TestDesktop]::Where($id) -eq 'none'; $i++) { Start-Sleep -Milliseconds 50 }
    Start-Sleep -Milliseconds 300
    Check 'the window is open' "$([TestDesktop]::Where($id) -ne 'none') $($window.HasExited)" 'True False'
    $remove = Get-Process -Id ([TestDesktop]::Launch("$System\WindowsPowerShell\v1.0\powershell.exe", "-NoProfile -ExecutionPolicy Bypass -File `"$PSScriptRoot\program-files.ps1`" -Action Remove -Target `"$to`" -From `"$from`"")); [void]$remove.Handle
    Check 'removed the first time, with the window open' "$($remove.WaitForExit(25000)) $($remove.ExitCode)" 'True 0'
    Check 'the window closed itself, and saved its place first' "$($window.WaitForExit(1000)) $($window.ExitCode) $(Test-There "$($mine.Settings)\window.txt")" 'True 0 True'
    Remove-Start "$folder\Other" $key
    Check 'the start entry of another copy stays' (@(Get-Traces $mine) -join ', ') 'settings in LocalAppData, start entry in Run, start entry in Explorer\StartupApproved\Run'
    Remove-Start $to $key
    Check 'history and settings of the person' "$(Remove-Data $mine.Settings) $(if (Test-There $mine.Settings) { [IO.Directory]::GetFileSystemEntries($mine.Settings) | ForEach-Object { [IO.Path]::GetFileName($_) } })" 'True '
    Check 'after: nothing' "$(@(Get-Traces $mine) -join ', ')" ''
    Check 'and nothing beside it' (Get-Around) ''
    Check 'the installed copy is as it was' (@(Get-Traces $real) -join ', ') $before
} finally {
    if ($service -and -not $service.HasExited) { $service.StandardInput.Close(); if (-not $service.WaitForExit(8000)) { $service.Kill() } }
    if ('TestDesktop' -as [type]) { [TestDesktop]::End() }
    foreach ($name in 'ALEFWALL_TEST_NAME', 'ALEFWALL_TRIAL', 'ALEFWALL_TRIAL_DIR', 'ALEFWALL_TRIAL_LOOKS', 'ALEFWALL_TRIAL_SERVICE') { [Environment]::SetEnvironmentVariable($name, $null) }
    [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($key, $false)
    if (Test-Path $folder) { [IO.Directory]::Delete($folder, $true) }
}
if ($bad) { "$bad wrong"; exit 1 } else { 'all as wanted' }
