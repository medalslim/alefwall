<#
Measures one version of the window on a separate Windows desktop that is never
shown, so nothing appears on the screen or taskbar. Changes no settings.
To stop a run early, create the file target\STOP-TESTS. See docs/testing.md.

Check: one start, confirms the window drew and that nothing reached the normal desktop.
Startup: six starts. Idle: memory, processor time and connections. Motion: the moving lines,
while visible, minimised and covered. Cycles: open, resize,
switch screens and close (native version only).
#>
param(
    [Parameter(Mandatory)][string]$Name,
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][ValidateSet('Check', 'Startup', 'Idle', 'Motion', 'Cycles')][string]$Mode,
    [int]$Seconds = 185,
    [ValidateRange(1, 250)][int]$Cycles = 50
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$Exe = Join-Path $root $Exe
$folder = Join-Path $root "target\compare\$Name-$Mode"
New-Item -ItemType Directory -Force $folder | Out-Null
$env:ALEFWALL_TEST_DIR = $folder; $env:ALEFWALL_TEST_SHOW = '1'
$env:ALEFWALL_TRIAL_DIR = $folder; $env:ALEFWALL_TRIAL_CYCLES = $Cycles
$env:ALEFWALL_TRIAL = if ($Mode -eq 'Cycles') { 'cycles' } else { 'idle' }
Add-Type -Path (Join-Path $PSScriptRoot 'Watch.cs') -ReferencedAssemblies System.Drawing
Add-Type -Path (Join-Path $PSScriptRoot 'TestDesktop.cs') -ReferencedAssemblies System.Drawing

$launches = @{ Check = 1; Startup = 6; Idle = 1; Motion = 2; Cycles = 1 }[$Mode]
$limit = @{ Check = 30; Startup = 75; Idle = $Seconds + 45; Motion = 150; Cycles = 30 + $Cycles }[$Mode]
[TestDesktop]::Begin((Join-Path $root 'target\STOP-TESTS'), $launches, $limit)
function Get-Apps { @(Get-Process -Id ([TestDesktop]::Pids()) -ErrorAction SilentlyContinue) }
try {
    switch ($Mode) {
        'Check' {
            $id = [TestDesktop]::Launch($Exe); Start-Sleep 3
            Write-Output "[$Name] colours drawn: $([TestDesktop]::ColoursNow($id, (Join-Path $folder 'window.png'))); processes: $((Get-Apps).Count)"
            $files = @(Get-ChildItem $folder -File | Where-Object Name -in 'opening', 'log.txt' | ForEach-Object Name) -join ', '
            Write-Output "[$Name] left by an unfinished or troubled start: $(if ($files) { $files } else { 'nothing' }); closed by its X in $([math]::Round([TestDesktop]::PressX($id))) ms"
        }
        'Startup' {
            $times = foreach ($i in 1..6) { [math]::Round([TestDesktop]::Startup($Exe)); [TestDesktop]::CloseApps(); Start-Sleep -Milliseconds 700 }
            $rest = @($times[1..5] | Sort-Object)
            Write-Output "[$Name] startup ms: first $($times[0]); next five $($times[1..5] -join ', '); median $($rest[2])"
        }
        'Idle' {
            $id = [TestDesktop]::Launch($Exe)
            $watcher = [powershell]::Create()
            [void]$watcher.AddScript('param($i, $s) [Watch]::Run($i, $s)').AddArgument($id).AddArgument([double]$Seconds)
            $running = $watcher.BeginInvoke()
            Start-Sleep 30
            $colours = [TestDesktop]::ColoursNow($id, [NullString]::Value)
            $cpu0 = (Get-Apps | Measure-Object CPU -Sum).Sum
            Start-Sleep 60
            $apps = Get-Apps; $cpu1 = ($apps | Measure-Object CPU -Sum).Sum
            $private = [math]::Round(($apps | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB, 1)
            Write-Output "[$Name] processes $($apps.Count); colours drawn $colours; private memory $private MB; processor time in 60 idle s: $([math]::Round($cpu1 - $cpu0, 3)) s"
            [void]$watcher.EndInvoke($running)
            Write-Output "[$Name] watched $Seconds s, $([Watch]::Samples) samples, longest gap $([int][Watch]::LongestGapMs) ms, still running at end: $((Get-Apps).Id -contains $id)"
            if ([Watch]::Seen.Count -eq 0) { Write-Output "[$Name] no connections or UDP endpoints seen" }
            foreach ($item in [Watch]::Seen.GetEnumerator()) { Write-Output "[$Name] $($item.Key), first at $($item.Value)" }
        }
        'Motion' {
            function Get-Load([int]$id, [int]$for) {
                $before = (Get-Process -Id $id).CPU; $c = [TestDesktop]::Cycles($id); $w = [Diagnostics.Stopwatch]::StartNew(); Start-Sleep $for; $c = ([TestDesktop]::Cycles($id) - $c) / $w.Elapsed.TotalSeconds / $speed; $now = Get-Process -Id $id
                "$([math]::Round(($now.CPU - $before) / $for * 100, 2)) % of one core over $for s, exact $([math]::Round($c * 100, 2)) %, Windows part $([math]::Round($now.PrivilegedProcessorTime.TotalSeconds / $now.TotalProcessorTime.TotalSeconds * 100)) %, $([math]::Round($now.PrivateMemorySize64 / 1MB, 1)) MB"
            }
            $speed = [TestDesktop]::CyclesPerSecond()
            $id = [TestDesktop]::Launch($Exe); Start-Sleep 5
            Write-Output "[$Name] visible: moving $([TestDesktop]::Moving($id)); $(Get-Load $id $Seconds)"
            [TestDesktop]::Show($id, 6); Start-Sleep 2
            Write-Output "[$Name] minimised: $(Get-Load $id 12)"
            [TestDesktop]::Show($id, 9); Start-Sleep 2
            Write-Output "[$Name] back again: moving $([TestDesktop]::Moving($id))"
            $front = [TestDesktop]::Launch($Exe); Start-Sleep 2
            [TestDesktop]::Cover($id, $front); Start-Sleep 3
            Write-Output "[$Name] covered: moving $([TestDesktop]::Moving($id)), the one in front $([TestDesktop]::Moving($front)); $(Get-Load $id 12)"
        }
        'Cycles' {
            $log = Join-Path $folder 'cycles.txt'; if (Test-Path $log) { Remove-Item $log }
            $id = [TestDesktop]::Launch($Exe); $process = Get-Process -Id $id; [void]$process.Handle
            $process.WaitForExit()
            Write-Output "[$Name] exit code $($process.ExitCode); cycles finished: $(@(Get-Content $log -ErrorAction SilentlyContinue).Count) of $Cycles"
            foreach ($line in Get-Content $log -ErrorAction SilentlyContinue) { $c = $line -split ' '; if ([int]$c[0] -in 1, 5, 10 -or [int]$c[0] % 25 -eq 0) { Write-Output ("  {0}: {1:n2} MB, GDI {2}, USER {3}, handles {4}" -f $c[0], ($c[1] / 1024), $c[2], $c[3], $c[4]) } }
        }
    }
} finally { [TestDesktop]::End() }
Write-Output "[$Name] normal desktop ('$([TestDesktop]::UsersDesktop)') checked $([TestDesktop]::LooksAtUsersDesktop) times; test windows found there: $([TestDesktop]::SeenByUser)"
