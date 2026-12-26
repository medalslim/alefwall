<# Times frames and clicks of the test build on a Windows desktop that is never shown.
Example: smooth.ps1 -Only normal,apps200 -Seconds 15
The busy test uses our own load program: below normal priority, at most 60 seconds, ended by
the file target\STOP-TESTS, and only when nothing else heavy is running.
"limits" is ordinary traffic, and "large" the same in a window that fills a screen. In "full"
and "fulllarge" every row in sight is busy. -Exe times another build, to compare. At 100 % scaling it fails above 20 MB or 3 % of one core. #>
param([string]$Only = '', [int]$Seconds = 15, [string]$Scale = '1', [string]$Live = '', [string]$Exe = '')
$ErrorActionPreference = 'Stop'; $Only = $Only -replace ' ', ','
$root = Split-Path $PSScriptRoot; $exe = "$root\target\trial\release\alefwall.exe"; $stop = "$root\target\STOP-TESTS"
if ($Exe) { $exe = (Resolve-Path $Exe).Path }
$tests = [ordered]@{
    normal   = @{}
    watch    = @{ ACT = 'watch' }
    limits   = @{ ACT = 'watch'; LIVE = 'counting' }
    large    = @{ ACT = 'watch'; LIVE = 'counting'; SIZE = '1920x1009' }
    full     = @{ ACT = 'watch'; APPS = '20' }
    fulllarge = @{ ACT = 'watch'; APPS = '20'; SIZE = '1920x1009' }
    scrolllarge = @{ ACT = 'scroll'; APPS = '200'; SIZE = '1920x1009' }
    behind   = @{ ACT = 'watch'; LIVE = 'counting' }
    jumping  = @{ ACT = 'watch'; DATA = 'wild'; DATA_EACH = '1000' }
    apps200  = @{ APPS = '200' }
    wild     = @{ DATA = 'wild'; DATA_EACH = '100' }
    slowdata = @{ DATA = 'slow' }
    scroll   = @{ ACT = 'scroll'; APPS = '200' }
    scroll24 = @{ ACT = 'scroll'; APPS = '24' }
    storm    = @{ LIVE = 'storm'; APPS = '500'; ACT = 'scroll' }
    list     = @{ LIVE = 'storm'; APPS = '500'; LIST = '1'; ACT = 'scroll' }
    liststill = @{ LIVE = 'storm'; APPS = '500'; LIST = '1' }
    ports    = @{ LIVE = 'storm'; APPS = '500'; PORTS = '1'; ACT = 'scroll' }
    openports = @{ LIVE = 'counting'; PORTS = '1' }
    openlarge = @{ LIVE = 'counting'; PORTS = '1'; SIZE = '1920x1009' }
    resize   = @{ ACT = 'resize' }
    slowpc   = @{ ACT = 'watch'; HOLD_UP = '130' }
    busy     = @{ LOAD = '1' }
    all      = @{ ACT = 'scroll'; APPS = '200'; DATA = 'wild'; DATA_EACH = '100'; LOAD = '1' }
}
$names = if ($Only) { $Only -split ',' } else { $tests.Keys }
$env:ALEFWALL_TEST_NAME = "-smooth$PID"; $env:SLINT_SCALE_FACTOR = $Scale
Add-Type -Path (Join-Path $PSScriptRoot 'TestDesktop.cs') -ReferencedAssemblies System.Drawing
Add-Type -Namespace Win -Name Shell -MemberDefinition '[DllImport("shell32.dll")] public static extern int SHQueryUserNotificationState(out int state);'
function Test-Quiet {
    $state = 0; [void][Win.Shell]::SHQueryUserNotificationState([ref]$state)
    $game = @(Get-Process -Name 'League of Legends' -ErrorAction SilentlyContinue).Count -gt 0
    $use = (Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average
    if ($state -in 2, 3, 4 -or $game -or $use -gt 30) { Write-Output "something full-screen or heavy is running (state $state, game $game, processor $use %)" }
}
[TestDesktop]::Begin($stop, 2 * @($names).Count, @($names).Count * ($Seconds + 12) + 10)
$speed = [TestDesktop]::CyclesPerSecond(); $over = 0
try {
    foreach ($name in $names) {
        $folder = "$root\target\smooth\$name-$Scale"; New-Item -ItemType Directory -Force $folder | Out-Null
        Remove-Item "$folder\smooth.txt" -ErrorAction SilentlyContinue
        Get-ChildItem env:ALEFWALL_TRIAL* | Remove-Item
        $env:ALEFWALL_TRIAL_DIR = $folder; $env:ALEFWALL_TRIAL_SECONDS = $Seconds
        if ($Live) { $env:ALEFWALL_TRIAL_LIVE = $Live }
        foreach ($set in $tests[$name].GetEnumerator()) { Set-Item "env:ALEFWALL_TRIAL_$($set.Key)" $set.Value }
        if ($env:ALEFWALL_TRIAL_LOAD) {
            $busy = Test-Quiet
            if ($busy) { Write-Output "[$name] SKIPPED: $busy"; continue }
            $env:ALEFWALL_TRIAL = 'load'; $env:ALEFWALL_TRIAL_STOP = $stop; $env:ALEFWALL_TRIAL_SECONDS = [math]::Min(60, $Seconds + 5)
            $load = [TestDesktop]::Launch($exe); $env:ALEFWALL_TRIAL_SECONDS = $Seconds
        }
        $env:ALEFWALL_TRIAL = 'smooth'
        $id = [TestDesktop]::Launch($exe); $app = Get-Process -Id $id; [void]$app.Handle
        if ($name -eq 'behind') { Start-Sleep 1; [TestDesktop]::WorkElsewhere() }
        Start-Sleep ($Seconds + 2); $app.Refresh(); $mb = [math]::Round($app.PrivateMemorySize64 / 1MB, 1)
        if (-not $app.WaitForExit(8000)) { Write-Output "[$name] did not finish" }
        $text = Get-Content "$folder\smooth.txt" -Raw -ErrorAction SilentlyContinue
        if ($text -match 'cycles (\d+)') {
            if ($name -in 'limits', 'large', 'full', 'fulllarge', 'behind' -and $Scale -eq '1' -and ($mb -gt 20 -or [double]$Matches[1] / $speed -gt 0.03)) { $over++; Write-Output "[$name] OVER THE LIMIT of 20 MB and 3 %" }
            $text = $text -replace 'cycles \d+', "processor $([math]::Round([double]$Matches[1] / $speed * 100, 2)) % of one core; $mb MB; exit $($app.ExitCode)"
        }
        Write-Output "[$name, scaling $Scale] $text"
        if ($env:ALEFWALL_TRIAL_LOAD) { [void](Wait-Process -Id $load -Timeout 10 -ErrorAction SilentlyContinue) }
    }
} finally { [TestDesktop]::End() }
Write-Output "test windows on the normal desktop: $([TestDesktop]::SeenByUser) (checked $([TestDesktop]::LooksAtUsersDesktop) times)"
exit [int]($over -gt 0)
