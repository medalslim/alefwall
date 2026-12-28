<# The window's own code and the service together, in a practice folder: made-up events, no
administrator rights, no window. Needs the trial builds of both; see docs/testing.md. #>
$ErrorActionPreference = 'Stop'
$top = Split-Path $PSScriptRoot
$folder = Join-Path $top "target\practice-$PID"; $mine = "$folder\mine"
$bad = 0
function Check([string]$What, $Got, $Want) { if ("$Got" -ceq "$Want") { "ok    $What" } else { $script:bad++; "WRONG ${What}: got '$Got', want '$Want'" } }
function Start-Service-Program {
    $how = [Diagnostics.ProcessStartInfo]::new("$folder\alefwall-service.exe", "--practice `"$folder`" alefwall-practice-$PID")
    $how.UseShellExecute = $false; $how.CreateNoWindow = $true; $how.RedirectStandardInput = $true
    [Diagnostics.Process]::Start($how)
}
function Look([bool]$With) {
    $env:ALEFWALL_TRIAL = 'look'; $env:ALEFWALL_TRIAL_DIR = $mine; $env:ALEFWALL_TRIAL_LOOKS = 5
    $env:ALEFWALL_TRIAL_SERVICE = if ($With) { "$folder|alefwall-practice-$PID" } else { $null }
    $one = Start-Process "$folder\alefwall.exe" -PassThru -WindowStyle Hidden
    if (-not $one.WaitForExit(40000)) { $one.Kill(); throw 'the window code took too long' }
    [IO.File]::ReadAllText("$mine\look.txt")
}
$service = $null
try {
    [void][IO.Directory]::CreateDirectory($mine)
    Copy-Item "$top\target\counter-trial\release\alefwall-service.exe" $folder
    Copy-Item "$top\target\trial\release\alefwall.exe" $folder
    $lines = foreach ($name in 'alefwall-service.exe', 'alefwall.exe') { "$((Get-FileHash "$folder\$name").Hash.ToLower()) *$name" }
    [IO.File]::WriteAllLines("$folder\sha256.txt", [string[]]$lines)
    # A history from before the service: one app, on yesterday's last minutes.
    $now = [long][Math]::Floor(([DateTime]::Now - [DateTime]::new(1601, 1, 1)).TotalMinutes)
    $day = [long][Math]::Floor($now / 1440) - 1; $minute = $day * 1440 + 1430
    $old = "alefwall history 3`nbegan {0:x}`nkeep 0`nopen {1:x} 5 {0:x}`napp`told app`tC:\old.exe`tOld app`t{0:x}`t{0:x}`t0`nday {1:x} 5 6 7`n{2:x} 1`n" -f $minute, $day, [long][Math]::Floor($minute / 60)
    [IO.File]::WriteAllText("$mine\history.txt", $old)

    $said = Look $true
    Check 'without its service the window says so' ($said -match "service: Not answering, so new activity may be missing") $true
    Check 'and shows the old history' ($said -match 'old app here True') $true
    Check 'which still belongs to the window' ($said -match 'keeps 92 days') $true
    [IO.File]::WriteAllText("$mine\history.txt", $old)

    $service = Start-Service-Program; Start-Sleep -Milliseconds 700
    $env:ALEFWALL_TRIAL_KEEP = 1
    $said = Look $true
    Check 'with the service all is well' ($said -match 'service: Watching, also when this window is closed') $true
    Check 'the old history came over, and new things are there' ($said -match 'old app here True, service itself here True') $true
    Check 'a click reaches it' ($said -match 'keeps 92 days') $true
    Check 'the My data page gets what it saved' ($said -match 'my data read True') $true
    Check 'the original is untouched' ([IO.File]::ReadAllText("$mine\history.txt") -ceq $old) $true
    $theirs = (Get-ChildItem "$folder\data\people").FullName
    Check 'the service has the old app' ([IO.File]::ReadAllText("$theirs\history.txt").Contains('old app')) $true
    $env:ALEFWALL_TRIAL_KEEP = $null
    $said = Look $true
    Check 'deleting removes the history in both places' ("$(Test-Path "$mine\history.txt") $(Test-Path "$theirs\history.txt")") 'False False'
    # Stopped as Windows would do it, then again.
    $service.StandardInput.Close(); Check 'the service ends well' "$($service.WaitForExit(8000)) $($service.ExitCode)" 'True 0'
    $service = Start-Service-Program; Start-Sleep -Milliseconds 700
    $env:ALEFWALL_TRIAL_KEEP = 1
    $said = Look $true
    Check 'what was deleted stays deleted' ($said -match 'old app here False, service itself here True') $true
    $service.Refresh(); $before = $service.TotalProcessorTime; Start-Sleep -Seconds 20; $service.Refresh()
    $busy = ($service.TotalProcessorTime - $before).TotalSeconds / 20 * 100; $size = $service.PrivateMemorySize64 / 1MB
    "service: {0:n1} MB, {1:n2} % of one core" -f $size, $busy
    Check 'at most 10 MB and 0.5 % of one core' ($size -le 10 -and $busy -le 0.5) $true
    $service.StandardInput.Close(); [void]$service.WaitForExit(8000)
    $env:ALEFWALL_TRIAL_DAYS = 8
    $said = Look $true
    Check 'without an answer, no change is claimed' ($said -match 'Not answering' -and $said -match 'keeps 92 days') $true
} finally {
    if ($service -and -not $service.HasExited) { $service.StandardInput.Close(); if (-not $service.WaitForExit(8000)) { $service.Kill() } }
    foreach ($name in 'ALEFWALL_TRIAL', 'ALEFWALL_TRIAL_DIR', 'ALEFWALL_TRIAL_SERVICE', 'ALEFWALL_TRIAL_LOOKS', 'ALEFWALL_TRIAL_KEEP', 'ALEFWALL_TRIAL_DAYS') { [Environment]::SetEnvironmentVariable($name, $null) }
    # A program that has just ended can keep its file for a moment.
    for ($try = 0; (Test-Path $folder) -and $try -lt 20; $try++) { try { [IO.Directory]::Delete($folder, $true) } catch { Start-Sleep -Milliseconds 250 } }
    if (Test-Path $folder) { "left behind: $folder"; $bad++ }
}
"$bad wrong"
exit [int]($bad -gt 0)
