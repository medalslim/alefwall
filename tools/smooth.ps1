<# Times frames and clicks of the test build on a Windows desktop that is never shown.
Example: smooth.ps1 -Only normal,apps200 -Seconds 15
The busy test uses our own load program: below normal priority, at most 60 seconds, ended by
the file target\STOP-TESTS, and only when nothing else heavy is running.
"limits" is ordinary traffic, and "large" the same in a window that fills a screen. In "full"
and "fulllarge" every row in sight is busy. -Exe times another build, to compare.
-Sample writes to sampled.txt which functions were at work. At 100 % scaling it fails above 20 MB or 3 % of one core. #>
param([string]$Only = '', [int]$Seconds = 15, [string]$Scale = '1', [string]$Live = '', [string]$Exe = '', [string]$Service = '', [switch]$Sample)
$ErrorActionPreference = 'Stop'; $Only = $Only -replace ' ', ','
$root = Split-Path $PSScriptRoot; $stop = "$root\target\STOP-TESTS"
# Small and capital letters are the same here, so this is one name and not two.
if (-not $Exe) { $Exe = "$root\target\trial\release\alefwall.exe" }
$Exe = (Resolve-Path $Exe).Path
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
    jumpinglarge = @{ ACT = 'watch'; DATA = 'wild'; DATA_EACH = '1000'; APPS = '20'; SIZE = '1920x1009' }
    usual    = @{ ACT = 'watch'; DATA = 'wild'; DATA_EACH = '1000'; SIZE = '1920x1009' }
    hand     = @{ ACT = 'hand'; DATA = 'wild'; DATA_EACH = '1000'; SIZE = '1920x1009' }
    handlong = @{ ACT = 'hand'; APPS = '200'; DATA = 'wild'; DATA_EACH = '1000'; SIZE = '1920x1009' }
    handlong500 = @{ ACT = 'hand'; APPS = '500'; DATA = 'wild'; DATA_EACH = '1000'; SIZE = '1920x1009' }
    handlist = @{ ACT = 'hand'; LIVE = 'storm'; APPS = '200'; LIST = '1'; SIZE = '1920x1009' }
    handlist500 = @{ ACT = 'hand'; LIVE = 'storm'; APPS = '500'; LIST = '1'; SIZE = '1920x1009' }
    pagesdata = @{ ACT = 'pages'; DATA = 'wild'; DATA_EACH = '1000'; SIZE = '1920x1009' }
    apps200  = @{ APPS = '200' }
    wild     = @{ DATA = 'wild'; DATA_EACH = '100' }
    slowdata = @{ DATA = 'slow' }
    scroll   = @{ ACT = 'scroll'; APPS = '200' }
    scroll24 = @{ ACT = 'scroll'; APPS = '24' }
    glide    = @{ ACT = 'glide'; APPS = '200' }
    glidelarge = @{ ACT = 'glide'; APPS = '200'; SIZE = '1920x1009' }
    glidelist = @{ ACT = 'glide'; LIVE = 'storm'; APPS = '200'; LIST = '1' }
    glideports = @{ ACT = 'glide'; LIVE = 'storm'; APPS = '200'; PORTS = '1' }
    rest     = @{ ACT = 'rest'; APPS = '200' }
    restlist = @{ ACT = 'rest'; LIVE = 'storm'; APPS = '200'; LIST = '1' }
    pages    = @{ ACT = 'pages'; LIVE = 'counting' }
    heard    = @{ ACT = 'heard'; LIVE = 'storm'; APPS = '20'; SIZE = '1920x1009' }
    tour     = @{ ACT = 'tour'; LIVE = 'counting' }
    tourlarge = @{ ACT = 'tour'; LIVE = 'counting'; SIZE = '1920x1009' }
    pageslarge = @{ ACT = 'pages'; LIVE = 'counting'; SIZE = '1920x1009' }
    storm    = @{ LIVE = 'storm'; APPS = '500'; ACT = 'scroll' }
    list     = @{ LIVE = 'storm'; APPS = '500'; LIST = '1'; ACT = 'scroll' }
    liststill = @{ LIVE = 'storm'; APPS = '500'; LIST = '1' }
    ports    = @{ LIVE = 'storm'; APPS = '500'; PORTS = '1'; ACT = 'scroll' }
    openports = @{ ACT = 'watch'; LIVE = 'counting'; PORTS = '1' }
    opendata = @{ ACT = 'watch'; LIVE = 'counting'; MYDATA = '1' }
    opendatalarge = @{ ACT = 'watch'; LIVE = 'counting'; MYDATA = '1'; SIZE = '1920x1009' }
    openlist = @{ ACT = 'watch'; LIVE = 'counting'; LIST = '1' }
    openlistlarge = @{ ACT = 'watch'; LIVE = 'counting'; LIST = '1'; SIZE = '1920x1009' }
    openlarge = @{ ACT = 'watch'; LIVE = 'counting'; PORTS = '1'; SIZE = '1920x1009' }
    resize   = @{ ACT = 'resize' }
    slowpc   = @{ ACT = 'watch'; HOLD_UP = '130' }
    busy     = @{ LOAD = '1' }
    all      = @{ ACT = 'scroll'; APPS = '200'; DATA = 'wild'; DATA_EACH = '100'; LOAD = '1' }
}
$names = if ($Only) { $Only -split ',' } else { $tests.Keys }
$rate = $env:ALEFWALL_TRIAL_RATE; $env:ALEFWALL_TEST_NAME = "-smooth$PID"; $env:SLINT_SCALE_FACTOR = $Scale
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
        $env:ALEFWALL_TRIAL_DIR = $folder; $env:ALEFWALL_TRIAL_MOVE = '1'; $env:ALEFWALL_TRIAL_SECONDS = $Seconds; if ($rate) { $env:ALEFWALL_TRIAL_RATE = $rate }
        # A practice service to ask, as folder|pipe.
        if ($Service) { $env:ALEFWALL_TRIAL_SERVICE = $Service }
        foreach ($set in $tests[$name].GetEnumerator()) { Set-Item "env:ALEFWALL_TRIAL_$($set.Key)" $set.Value }
        if ($Live) { $env:ALEFWALL_TRIAL_LIVE = $Live }
        if ($env:ALEFWALL_TRIAL_LOAD) {
            $busy = Test-Quiet
            if ($busy) { Write-Output "[$name] SKIPPED: $busy"; continue }
            $env:ALEFWALL_TRIAL = 'load'; $env:ALEFWALL_TRIAL_STOP = $stop; $env:ALEFWALL_TRIAL_SECONDS = [math]::Min(60, $Seconds + 5)
            $load = [TestDesktop]::Launch($Exe); $env:ALEFWALL_TRIAL_SECONDS = $Seconds
        }
        $env:ALEFWALL_TRIAL = 'smooth'
        if ($Sample) { $env:ALEFWALL_TRIAL_SAMPLE = '1' }
        $id = [TestDesktop]::Launch($Exe); $app = Get-Process -Id $id; [void]$app.Handle
        # What really runs, so that two versions are never mixed up.
        $ran = Get-Item $app.MainModule.FileName; Write-Output "[$name] window $($ran.Name) $($ran.VersionInfo.FileVersion)"
        if ($name -eq 'behind') { Start-Sleep 1; [TestDesktop]::WorkElsewhere() }
        Start-Sleep ($Seconds + 2); $app.Refresh(); $mb = [math]::Round($app.PrivateMemorySize64 / 1MB, 1)
        if (-not $app.WaitForExit(8000)) { Write-Output "[$name] did not finish" }
        $text = Get-Content "$folder\smooth.txt" -Raw -ErrorAction SilentlyContinue
        # Without moving lights the amounts say little about real use.
        $still = $name -in 'behind', 'opendata', 'opendatalarge', 'openports', 'openlist', 'openlistlarge', 'openlarge', 'list', 'liststill', 'ports', 'restlist', 'handlist', 'handlist500', 'glidelist', 'glideports', 'heard', 'tour', 'tourlarge'
        if (-not $still -and -not ($text -match 'moving lanes ([\d.]+)' -and [double]$Matches[1] -ge 1)) { $over++; Write-Output "[$name] THE LIGHTS DID NOT MOVE" }
        if ($text) { $text = [regex]::Replace($text, '(part .*, )cycles (\d+);', { param($m) "$($m.Groups[1].Value)$([math]::Round([double]$m.Groups[2].Value / $speed * 100, 2)) %" }) }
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
