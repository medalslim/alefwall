<# The guard's own question after Windows has asked, on the hidden desktop. Needs the trial build of
the guard. The picture goes to target\question.png. #>
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Add-Type -Path "$PSScriptRoot\TestDesktop.cs" -ReferencedAssemblies System.Drawing
$guard = "$root\target\counter-trial\release\alefwall-guard.exe"; $bad = 0; $yes = 6; $no = 7
function Check([string]$What, $Got, $Want) { if ("$Got" -ceq "$Want") { "ok    $What" } else { $script:bad++; "WRONG ${What}: got '$Got', want '$Want'" } }
function Start-Question([int]$Apps) {
    $script:one = Get-Process -Id ([TestDesktop]::Launch($guard, "--question $Apps", $true)); [void]$one.Handle
    Start-Sleep -Milliseconds 700
}
function Ended { if ($one.WaitForExit(3000)) { $one.ExitCode } else { 'still open' } }
[TestDesktop]::Begin("$root\target\stop-question", 6, 60)
try {
    Start-Question 3
    Check 'it is there, although the program was started hidden' ([TestDesktop]::ColoursNow($one.Id, "$root\target\question.png") -gt 1) $true
    Check 'Enter means No' ([TestDesktop]::EnterPresses($one.Id)) $no
    [TestDesktop]::Press($one.Id, $no); Check 'No is told' (Ended) 10
    Start-Question 3; [TestDesktop]::Press($one.Id, $yes); Check 'Yes is told' (Ended) 0
    Start-Question 30; [TestDesktop]::Press($one.Id, $yes); Start-Sleep -Milliseconds 300
    # Windows takes a moment before it shows the next one.
    foreach ($try in 1..50) { if ([TestDesktop]::Where($one.Id) -ne 'none') { break }; Start-Sleep -Milliseconds 100 }
    Check 'more apps than fit need another Yes' $one.HasExited $false
    [TestDesktop]::Press($one.Id, $no); Check 'and one No is enough' (Ended) 10
    [TestDesktop]::WorkElsewhere(); Start-Question 3; Start-Sleep -Milliseconds 600
    Check 'an ordinary window behind it is fine' $one.HasExited $false
    [TestDesktop]::StayInFront(5)
    Check 'one that keeps covering it ends it, and nothing is approved' (Ended) 11
    Check 'nothing reached the normal desktop' ([TestDesktop]::SeenByUser) 0
} finally { [TestDesktop]::End() }
"$bad wrong"
exit [int]($bad -gt 0)
