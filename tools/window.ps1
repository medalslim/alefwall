<# Tests the real window on a Windows desktop that is never shown: one copy only, its place, and
other scalings. Needs the test build; see smooth.ps1. #>
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot; $exe = "$root\target\trial\release\alefwall.exe"
$folder = "$root\target\window-test"; New-Item -ItemType Directory -Force $folder | Out-Null
$file = "$folder\window.txt"
$env:ALEFWALL_TEST_NAME = "-window$PID"; $env:ALEFWALL_TRIAL = 'idle'; $env:ALEFWALL_TRIAL_DIR = $folder
$env:SLINT_SCALE_FACTOR = $null
Add-Type -Path (Join-Path $PSScriptRoot 'TestDesktop.cs') -ReferencedAssemblies System.Drawing
$bad = 0; $all = 0
function Check([string]$What, $Got, $Want) { $script:all++; if ("$Got" -eq "$Want") { "ok    $What" } else { $script:bad++; "WRONG ${What}: got '$Got', want '$Want'" } }
function Start-Window([string]$Place) {
    if ($Place) { [IO.File]::WriteAllText($file, $Place) } else { Remove-Item $file -ErrorAction SilentlyContinue }
    Open-Window
}
function Open-Window {
    $id = [TestDesktop]::Launch($exe)
    for ($i = 0; $i -lt 100 -and [TestDesktop]::Where($id) -eq 'none'; $i++) { Start-Sleep -Milliseconds 50 }
    Start-Sleep -Milliseconds 300; $id
}
function Close-Window([int]$Id) { if ([TestDesktop]::PressX($Id) -lt 0) { 'WRONG it did not close'; $script:bad++ } }
[TestDesktop]::Begin("$root\target\STOP-TESTS", 20, 130)
try {
    $id = Start-Window ''
    $middle = [TestDesktop]::Where($id); "first start: $middle"
    Check 'Windows sees it as PerMonitorV2' ([TestDesktop]::PerMonitorV2($id)) $true
    Close-Window $id
    $id = Start-Window "200 150 900 650 normal`n"; $there = [TestDesktop]::Where($id)
    Check 'opens where it was' (($there -split ' ')[0, 1] -join ' ') '200 150'
    Close-Window $id; $id = Open-Window
    Check 'and again, without growing' ([TestDesktop]::Where($id)) $there
    [TestDesktop]::Show($id, 3); Start-Sleep -Milliseconds 400; Close-Window $id
    Check 'maximised is remembered with the usual place' ([IO.File]::ReadAllText($file).Trim()) '200 150 900 650 maximised'
    $id = Open-Window
    Check 'opens maximised' ([TestDesktop]::Where($id) -match 'maximised') $true
    [TestDesktop]::Show($id, 9); Start-Sleep -Milliseconds 400
    Check 'and goes back to its usual place' ([TestDesktop]::Where($id)) $there
    [TestDesktop]::Show($id, 6); Start-Sleep -Milliseconds 400

    $second = Get-Process -Id ([TestDesktop]::Launch($exe)); [void]$second.Handle
    Check 'a second start ends by itself' "$($second.WaitForExit(3000)) $($second.ExitCode)" 'True 0'
    Start-Sleep -Milliseconds 400
    Check 'and brings the minimised window back' ([TestDesktop]::Where($id)) $there
    [TestDesktop]::Show($id, 6); Start-Sleep -Milliseconds 400; Close-Window $id
    Check 'closed while minimised, the place is right' ([IO.File]::ReadAllText($file).Trim()) '200 150 900 650 normal'

    foreach ($bad_place in '-9000 100 1200 760 normal', '-32000 -32000 1200 760 normal', 'rubbish') {
        $id = Start-Window $bad_place
        Check "'$bad_place' opens in the middle" ([TestDesktop]::Where($id)) $middle
        Close-Window $id
    }

    # As if it were dragged to a screen at 150 %, and back.
    $id = Start-Window "200 150 900 650 normal`n"; $size = $there -split ' '
    [TestDesktop]::Rescale($id, 144, 200, 150, 1.5 * $size[2], 1.5 * $size[3]); Start-Sleep -Milliseconds 700
    "after a move to 150 %: $([TestDesktop]::Where($id)), colours $([TestDesktop]::ColoursNow($id, "$folder\150.png"))"
    [TestDesktop]::Rescale($id, 96, 200, 150, $size[2], $size[3]); Start-Sleep -Milliseconds 700
    Check 'and back at 100 %' ([TestDesktop]::Where($id)) $there

    # The start screen is for somebody new, and is remembered at once.
    $new = "$folder\new-$PID"; [void][IO.Directory]::CreateDirectory($new); $env:ALEFWALL_TRIAL_DIR = $new; $env:ALEFWALL_TRIAL_GUARD = "$new|nobody-$PID"
    Close-Window $id
    $id = Open-Window
    Check 'somebody new is asked once' ([IO.File]::Exists("$new\settings.txt")) $true
    Close-Window $id; [IO.File]::Delete("$new\settings.txt")
    $id = Open-Window
    Check 'and not somebody who has used it before' ([IO.File]::Exists("$new\settings.txt")) $false
    Close-Window $id; [IO.Directory]::Delete($new, $true); $env:ALEFWALL_TRIAL_DIR = $folder; $env:ALEFWALL_TRIAL_GUARD = $null
    $id = Start-Window "200 150 900 650 normal`n"

    # "Save report", with Windows' own question for a folder.
    $reports = "$folder\reports"; if (Test-Path $reports) { Remove-Item "$reports\*" } else { [void](New-Item -ItemType Directory $reports) }
    $env:ALEFWALL_TRIAL = 'report'; $env:ALEFWALL_TRIAL_DIR = $reports; $env:ALEFWALL_TRIAL_LIVE = 'counting'
    $saver = Get-Process -Id ([TestDesktop]::Launch($exe)); [void]$saver.Handle
    [void]$saver.WaitForExit(25000)
    Check 'a report is saved where it was asked for, and never over another' ([IO.File]::ReadAllText("$reports\report.txt")) "Cancel: asked true, message '', files 0`nOK: asked true, message 'Report saved in reports', files 2`nOK again: asked true, message 'Report saved in reports', files 4`n"
    $env:ALEFWALL_TRIAL = 'idle'; $env:ALEFWALL_TRIAL_DIR = $folder; $env:ALEFWALL_TRIAL_LIVE = $null

    [TestDesktop]::Freeze($id)
    $time = [Diagnostics.Stopwatch]::StartNew(); $other = Open-Window
    Check 'a frozen window does not keep a new one from opening' ([TestDesktop]::Where($other) -ne 'none') $true
    "that took $([math]::Round($time.Elapsed.TotalSeconds, 1)) s"
    Close-Window $other
} finally { [TestDesktop]::End() }
"$($all - $bad) of $all as wanted; test windows on the normal desktop: $([TestDesktop]::SeenByUser)"
exit [int]($bad -gt 0)
