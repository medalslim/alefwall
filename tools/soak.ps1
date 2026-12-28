<# Keeps test windows open for long on the hidden desktop and notes what they hold: private memory,
their own heap (in use, and taken from Windows), and handles. From the second quarter to the last it may
grow by -Grow MB and 5 handles at most, and it always stays under -Most MB.

Usage: soak.ps1 -Name storm -Set 'LIVE=storm;APPS=40;HURRY=50' [-Seconds 900] [-Every 15] [-Grow 0.5] [-Most 20]
Each word of -Set is one ALEFWALL_TRIAL_ setting. HURRY makes the pauses between looks shorter.
MINUTE is the number of looks in a minute, and CHANGE after how many looks an app makes way for another. #>
param([string]$Name = 'watch', [string]$Set = 'LIVE=counting', [int]$Seconds = 900, [int]$Every = 15, [string]$Exe = '', [double]$Grow = 0.5, [double]$Most = 20)
$ErrorActionPreference = 'Stop'; $bad = 0; $root = Split-Path $PSScriptRoot
if (-not $Exe) { $Exe = "$root\target\trial\release\alefwall.exe" }
$folder = "$root\target\soak\$Name"; if (Test-Path $folder) { Remove-Item -Recurse -Force $folder }; [void][IO.Directory]::CreateDirectory($folder)
$env:ALEFWALL_TEST_NAME = "-soak$PID"
Get-ChildItem env:ALEFWALL_TRIAL* | Remove-Item
$env:ALEFWALL_TRIAL = 'smooth'; $env:ALEFWALL_TRIAL_DIR = $folder; $env:ALEFWALL_TRIAL_MOVE = '1'; $env:ALEFWALL_TRIAL_ACT = 'watch'
$env:ALEFWALL_TRIAL_SECONDS = $Seconds; $env:ALEFWALL_TRIAL_SOAK = $Every
foreach ($one in $Set -split ';') { $what, $value = $one -split '=', 2; Set-Item "env:ALEFWALL_TRIAL_$what" $value }
Add-Type -Path (Join-Path $PSScriptRoot 'TestDesktop.cs') -ReferencedAssemblies System.Drawing
[TestDesktop]::Begin("$root\target\STOP-TESTS", 1, $Seconds + 40)
try {
    $id = [TestDesktop]::Launch((Resolve-Path $Exe).Path); $app = Get-Process -Id $id; [void]$app.Handle
    $app.PriorityClass = 'BelowNormal'
    Start-Sleep 8; $moving = [TestDesktop]::Moving($id)
    if (-not $app.WaitForExit(($Seconds + 20) * 1000)) { Write-Output "[$Name] did not finish" }
    $lines = Get-Content "$folder\grows.txt"
    "[$Name] lights moving $moving; $($lines.Count) notes; exit $($app.ExitCode)"
    $lines | Where-Object { [array]::IndexOf($lines, $_) % [math]::Max(1, [int]($lines.Count / 12)) -eq 0 -or $_ -eq $lines[-1] }
    $sizes = [double[]]@($lines | ForEach-Object { [double]($_ -replace '^.*? s: (\d+) KB.*$', '$1') / 1024 }); $handles = [int[]]@($lines | ForEach-Object { $_ -replace '^.*handles (\d+) .*$', '$1' })
    $n = $sizes.Count; $part = [int][math]::Floor($n / 4); if ($part -lt 2) { throw 'too short to say anything' }
    $of = { param($all, $from) ($all[$from..($from + $part - 1)] | Measure-Object -Average).Average }
    $more = (& $of $sizes ($n - $part)) - (& $of $sizes $part); $kept = (& $of $handles ($n - $part)) - (& $of $handles $part); $top = ($sizes | Measure-Object -Maximum).Maximum
    "{0:n2} MB more in the last quarter than in the second, {1:n0} handles more, {2:n1} MB at most" -f $more, $kept, $top
    if (-not $moving) { $bad++; 'WRONG: the lights did not move' }
    if ($more -gt $Grow -or $kept -gt 5) { $bad++; 'WRONG: it grows' }
    if ($top -gt $Most) { $bad++; "WRONG: more than $Most MB" }
} finally { [TestDesktop]::End() }
"seen on the normal desktop: $([TestDesktop]::SeenByUser)"
"$bad wrong"
exit [int]($bad -gt 0)
