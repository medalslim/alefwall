<# Tests the tray icon with a taskbar of our own, on a Windows desktop that is never shown, and a
practice service. The person's own taskbar and settings are not touched. #>
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$folder = "$root\target\tray-test-$PID"; $pipe = "alefwall-tray-$PID"
$env:ALEFWALL_TEST_NAME = "-tray$PID"; $env:ALEFWALL_TRIAL_SERVICE = "$folder|$pipe"
Add-Type -Path "$PSScriptRoot\TestDesktop.cs", "$PSScriptRoot\FakeTaskbar.cs" -ReferencedAssemblies System.Drawing
$bad = 0
function Check([string]$What, $Got, $Want) { if ("$Got" -ceq "$Want") { "ok    $What" } else { $script:bad++; "WRONG ${What}: got '$Got', want '$Want'" } }
function Wait-For([scriptblock]$Is) { for ($i = 0; $i -lt 150 -and -not (& $Is); $i++) { Start-Sleep -Milliseconds 100 } }
function Start-Practice {
    $how = [Diagnostics.ProcessStartInfo]::new("$folder\alefwall-service.exe", "--practice `"$folder`" $pipe")
    $how.UseShellExecute = $false; $how.CreateNoWindow = $true; $how.RedirectStandardInput = $true
    [Diagnostics.Process]::Start($how)
}
$service = $null; $n = "`n"; $icons = @()
[void][IO.Directory]::CreateDirectory($folder)
Copy-Item "$root\target\counter-trial\release\alefwall-service.exe", "$root\target\counter-trial\release\alefwall-tray.exe" $folder
$lines = foreach ($name in 'alefwall-service.exe', 'alefwall-tray.exe') { "$((Get-FileHash "$folder\$name").Hash.ToLower()) *$name" }
[IO.File]::WriteAllLines("$folder\sha256.txt", [string[]]$lines)
[TestDesktop]::Begin("$root\target\STOP-TESTS", 8, 100)
try {
    # There is no taskbar yet, as early after signing in.
    $id = [TestDesktop]::Launch("$folder\alefwall-tray.exe"); $icons += $id; Start-Sleep -Milliseconds 500
    [FakeTaskbar]::Start(); Wait-For { [FakeTaskbar]::Log -match 'version' }
    Check 'waits for the taskbar' ([FakeTaskbar]::Log.StartsWith('add version 4')) $true
    Check 'says that the service is not answering' ([FakeTaskbar]::Tip.StartsWith("Alefwall has a problem${n}The service isn't answering")) $true
    [FakeTaskbar]::SaveIcon("$root\target\tray-away.png"); $away = [FakeTaskbar]::Colour()
    $service = Start-Practice; Wait-For { [FakeTaskbar]::Tip -match 'is off' }
    Check 'finds the service when it is there' ([FakeTaskbar]::Tip.StartsWith("Alefwall is off${n}Nothing is blocked")) $true
    Check 'and has another colour then' ("$away -> $([FakeTaskbar]::Colour())") 'FF6B61 -> 85858A'
    $fresh = (Get-Process -Id $id).PrivateMemorySize64 / 1MB
    $size = [FakeTaskbar]::Screen(); $first = $null
    foreach ($place in @(1, 1), @(($size[0] - 1), 1), @(1, ($size[1] - 1)), @(($size[0] - 1), ($size[1] - 1))) {
        $said = [FakeTaskbar]::OpenMenu($place[0], $place[1], "$root\target\tray-menu.png"); [FakeTaskbar]::Choose(0)
        Check "the menu at $($place -join ', ')" ($said -replace '\t(VPN (on|off|is off|not connected|connected)|No VPN found|Can''t tell[^|]*)') "on screen|Alefwall is off||&Open Alefwall|&Hide icon"
    }
    Check 'nothing was opened by all this' (Test-Path "$folder\opened.txt") $false
    [FakeTaskbar]::Click(0x400, 300, 300); Wait-For { Test-Path "$folder\opened.txt" }
    Check 'a click opens the window' (Test-Path "$folder\opened.txt") $true
    $second = Get-Process -Id ([TestDesktop]::Launch("$folder\alefwall-tray.exe")); [void]$second.Handle
    Check 'a second one ends by itself' $second.WaitForExit(3000) $true

    [FakeTaskbar]::End(); [FakeTaskbar]::Log = ''; [FakeTaskbar]::Start(); [FakeTaskbar]::SayBack(); Wait-For { [FakeTaskbar]::Log -match 'version' }
    Check 'comes back after Explorer' ([FakeTaskbar]::Log) 'add version 4 '
    $service.Kill(); [void]$service.WaitForExit(3000); Wait-For { [FakeTaskbar]::Tip -match "isn't answering" }
    Check 'a killed service is told, with the time' ([FakeTaskbar]::Tip -match "isn't answering since \d") $true
    $service = Start-Practice; Wait-For { [FakeTaskbar]::Tip -match 'is off' }
    Check 'and when it is back' ([FakeTaskbar]::Tip.StartsWith("Alefwall is off")) $true

    $tray = Get-Process -Id $id; $before = [TestDesktop]::Cycles($id); Start-Sleep -Seconds 12
    $busy = ([TestDesktop]::Cycles($id) - $before) / 12 / [TestDesktop]::CyclesPerSecond() * 100
    $tray.Refresh(); "memory {0:n1} MB, {1:n1} MB after the menu, processor {2:n3} % of one core" -f $fresh, ($tray.PrivateMemorySize64 / 1MB), $busy
    Check 'at most 3 MB and 0.1 % of one core' ($fresh -le 3 -and $tray.PrivateMemorySize64 -le 3MB -and $busy -le 0.1) $true
    [FakeTaskbar]::Log = ''; [void][FakeTaskbar]::OpenMenu(300, 300, ""); [FakeTaskbar]::Choose(3)
    Check 'hiding it ends it' $tray.WaitForExit(3000) $true
    Check 'and takes the icon away' ([FakeTaskbar]::Log.EndsWith('delete ')) $true
    Check 'the service goes on' $service.HasExited $false

    foreach ($look in @(96, 0, 16), @(144, 0, 24), @(192, 1, 32)) {
        $env:ALEFWALL_TRIAL_DPI = $look[0]; $env:ALEFWALL_TRIAL_LIGHT = $look[1]
        $id = [TestDesktop]::Launch("$folder\alefwall-tray.exe"); Wait-For { [FakeTaskbar]::IconSize -eq $look[2] -and [FakeTaskbar]::Tip -match 'is off' }; Start-Sleep -Milliseconds 500
        [FakeTaskbar]::SaveIcon("$root\target\tray-$($look[0]).png")
        Check "drawn for $($look[0] / 0.96) %, and easy to see" "$([FakeTaskbar]::IconSize) $([int]([FakeTaskbar]::Contrast() -split ' ')[$look[1]] -gt 80) $([FakeTaskbar]::Colour())" "$($look[2]) True $(('85858A', '7C7C82')[$look[1]])"
        Stop-Process -Id $id; Start-Sleep -Milliseconds 300
    }
    Check 'nothing reached the normal desktop' ([TestDesktop]::SeenByUser) 0
} finally {
    if ($service -and -not $service.HasExited) { $service.StandardInput.Close(); if (-not $service.WaitForExit(8000)) { $service.Kill() } }
    [TestDesktop]::End(); Start-Sleep -Milliseconds 300
    [IO.Directory]::Delete($folder, $true)
    # The practice list that stood in for the one of programs that start with Windows.
    foreach ($one in $icons) { [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree("Software\Alefwall practice $one", $false) }
}
"$bad wrong"
exit [int]($bad -gt 0)
