<# Watches memory while the test build's window stays open with 500 made-up apps, each look
opening 400 connections and counting as one minute of history. Runs on a Windows desktop that
is never shown. To stop early, create the file target\STOP-TESTS. #>
param([ValidateRange(20, 1800)][int]$Seconds = 60, [int]$Each = 40, [int]$Apps = 500)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot; $exe = "$root\target\native-trial\release\alefwall.exe"; $stop = "$root\target\STOP-TESTS"
$folder = "$root\target\long-run"; New-Item -ItemType Directory -Force $folder | Out-Null
Get-ChildItem $folder -Filter 'history.*' | Remove-Item
Get-ChildItem env:ALEFWALL_TRIAL* | Remove-Item
$env:ALEFWALL_TRIAL = 'stay'; $env:ALEFWALL_TRIAL_LIVE = 'storm'; $env:ALEFWALL_TRIAL_DIR = $folder
$env:ALEFWALL_TRIAL_APPS = $Apps; $env:ALEFWALL_TRIAL_DATA_EACH = $Each; $env:ALEFWALL_TEST_NAME = "-long$PID"
Add-Type -Path (Join-Path $PSScriptRoot 'TestDesktop.cs') -ReferencedAssemblies System.Drawing
[TestDesktop]::Begin($stop, 1, $Seconds + 40)
try {
    $app = Get-Process -Id ([TestDesktop]::Launch($exe)); [void]$app.Handle
    $end = (Get-Date).AddSeconds($Seconds); $next = [math]::Max(3, [int]($Seconds / 20))
    while ((Get-Date) -lt $end -and -not $app.HasExited -and -not (Test-Path $stop)) {
        Start-Sleep $next; $app.Refresh()
        if ($app.HasExited) { break }
        $size = (Get-ChildItem $folder -Filter 'history.*' | Measure-Object Length -Sum).Sum
        Write-Output ('{0,5:n0} s  {1,6:n1} MB  {2,4} handles  {3,3} threads  {4,6:n0} KB on disk' -f ((Get-Date) - $app.StartTime).TotalSeconds, ($app.PrivateMemorySize64 / 1MB), $app.HandleCount, $app.Threads.Count, ($size / 1KB))
    }
    Write-Output "still running at the end: $(-not $app.HasExited)"
    if (Test-Path "$folder\log.txt") { Get-Content "$folder\log.txt" -Tail 5 }
} finally { [TestDesktop]::End() }
Write-Output "test windows on the normal desktop: $([TestDesktop]::SeenByUser)"
