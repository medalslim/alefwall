<# Runs compare.ps1 for several scalings at once, each on its own hidden desktop.
Example: several.ps1 -Mode Motion -Scales 1,1.5 -Seconds 30 #>
param([string]$Mode = 'Motion', [string[]]$Scales = @('1'), [int]$Seconds = 30, [string]$Exe = 'target\trial\release\alefwall.exe', [string]$Tag = 'glass')
$root = Split-Path $PSScriptRoot; $ps = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
$Scales = $Scales -split ','
$runs = foreach ($scale in $Scales) {
    $name = "$Tag-$($scale -replace '\.', '_')"; $env:ALEFWALL_TEST_NAME = "-$name-$Mode"; $env:SLINT_SCALE_FACTOR = $scale
    $out = "$root\target\compare\$name-$Mode.txt"
    @{ Out = $out; Process = Start-Process $ps -NoNewWindow -PassThru -RedirectStandardOutput $out -RedirectStandardError "$out.err" -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$root\tools\compare.ps1`"", '-Name', $name, '-Exe', $Exe, '-Mode', $Mode, '-Seconds', $Seconds }
    Start-Sleep -Milliseconds 700
}
$runs | ForEach-Object { $_.Process.WaitForExit(); Get-Content $_.Out, "$($_.Out).err" }
