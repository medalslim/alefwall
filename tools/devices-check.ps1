<# Tries "Stop other devices connecting" and "Allow again" on Windows' real rules, about 20 seconds.
It adds one rule of its own, for a program that doesn't exist, lets the installed guard's program
turn it off and on, and removes it again. No other rule is touched: it saves all rules and the main
settings of Windows Firewall first, in target\devices-check, and compares them line by line after.
The saved copy names programs of this PC, so it isn't for sharing. Needs Alefwall 0.15.0 or later under Program Files.

  -Rehearse  only looks whether all is there, and saves and compares once. Changes nothing, and Windows asks nothing.
  -Run       Windows asks once.

If it was cut short, -Run removes the rule of the last time first. #>
param([switch]$Rehearse, [switch]$Run, [switch]$Part)
$env:PSModulePath = [IO.Path]::Combine([Environment]::GetFolderPath('System'), 'WindowsPowerShell\v1.0\Modules')
$ErrorActionPreference = 'Stop'
$shell = [IO.Path]::Combine([Environment]::GetFolderPath('System'), 'WindowsPowerShell\v1.0\powershell.exe')
$guard = [IO.Path]::Combine([Environment]::GetFolderPath('ProgramFiles'), 'Alefwall', 'alefwall-guard.exe')
$id = 'AlefwallDevicesCheck'; $app = 'C:\Alefwall check\nobody.exe'
$list = 'SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules'

function Read-Rules {
    $all = @{}; $key = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($list)
    try { foreach ($name in $key.GetValueNames()) { $all[$name] = "$($key.GetValue($name))" } } finally { $key.Close() }
    $all
}
function Get-Others($Rules) { (@($Rules.Keys | Where-Object { $_ -ne $id } | Sort-Object | ForEach-Object { "$_ $($Rules[$_])" }) -join "`n") }
# All rules but ours, and whether Windows Firewall is on, one line each. Reading needs no rights.
function Get-Picture {
    $rules = Read-Rules
    $lines = @($rules.Keys | Where-Object { $_ -ne $id } | ForEach-Object { "$_ $($rules[$_])" })
    foreach ($part in 'DomainProfile', 'StandardProfile', 'PublicProfile') {
        $key = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($list.Replace('FirewallRules', $part))
        if (-not $key) { continue }
        try { $lines += foreach ($name in $key.GetValueNames()) { "$part $name=$($key.GetValue($name))" } } finally { $key.Close() }
    }
    [string[]]($lines | Sort-Object -CaseSensitive)
}
function Save-Picture([string]$Name) {
    $folder = [IO.Path]::Combine((Split-Path $PSScriptRoot), 'target', 'devices-check'); [void][IO.Directory]::CreateDirectory($folder)
    $file = [IO.Path]::Combine($folder, "$Name.txt"); [IO.File]::WriteAllLines($file, (Get-Picture)); $file
}
function Compare-Pictures([string]$Before, [string]$After) {
    $a = [Collections.Generic.HashSet[string]]::new([IO.File]::ReadAllLines($Before)); $b = [Collections.Generic.HashSet[string]]::new([IO.File]::ReadAllLines($After))
    $gone = @($a | Where-Object { -not $b.Contains($_) }).Count; $new = @($b | Where-Object { -not $a.Contains($_) }).Count
    if ($gone + $new) { "DIFFERENT: $gone lines gone, $new new. Compare the two files in target\devices-check" } else { "$($a.Count) other rules and settings, compared line by line: nothing changed" }
}
function Get-Ours { $text = (Read-Rules)[$id]; if (-not $text) { 'gone' } elseif ($text -match '\|Active=TRUE\|') { 'on' } else { 'off' } }
function Test-Ready { (Test-Path -LiteralPath $guard) -and [version](Get-Item -LiteralPath $guard).VersionInfo.ProductVersion -ge [version]'0.15.0' }

if ($Rehearse) { "$((Read-Rules).Count) rules can be read, our own is $(Get-Ours), the installed guard is $(if (Test-Ready) { 'new enough' } else { 'missing or too old' })"; Compare-Pictures (Save-Picture 'rehearsal-1') (Save-Picture 'rehearsal-2'); exit 0 }
if ($Run -and -not $Part) {
    if (-not (Test-Ready)) { 'Alefwall 0.15.0 has to be installed first. Nothing was changed.'; exit 2 }
    # The part with rights is exactly this text, whatever happens to the file meanwhile.
    $quote = { param($Words) "'" + $Words.Replace("'", "''") + "'" }
    $sum = { param($Bytes) [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($Bytes)).Replace('-', '') }
    $start = '$b = [IO.File]::ReadAllBytes(' + (& $quote $PSCommandPath) + '); if ([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($b)).Replace(''-'', '''') -ne ''' + (& $sum ([IO.File]::ReadAllBytes($PSCommandPath))) + ''') { exit 99 }; . ([scriptblock]::Create([Text.Encoding]::UTF8.GetString($b))) -Part'
    $code = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($start))
    $before = Save-Picture "before-$(Get-Date -Format yyyyMMdd-HHmmss)"
    try { $it = Start-Process $shell -Verb RunAs -WindowStyle Hidden -PassThru -Wait -ArgumentList "-NoProfile -ExecutionPolicy Bypass -EncodedCommand $code" } catch { 'Windows was told No, or could not ask. Nothing was changed.'; exit 98 }
    # What it found is seen from here too, without rights.
    "it ended with $($it.ExitCode): $(switch ($it.ExitCode) { 0 { 'all as it should be' } 1 { 'something was wrong' } 97 { 'OUR RULE IS STILL THERE, run it again' } 99 { 'the script was changed meanwhile, nothing was started' } default { "step $_ went wrong" } }). Our own rule is $(Get-Ours)."
    Compare-Pictures $before (Save-Picture ([IO.Path]::GetFileNameWithoutExtension($before).Replace('before', 'after')))
    exit $it.ExitCode
}
if (-not $Part) { Get-Help $PSCommandPath; exit 2 }

# From here on as administrator, without a window. The exit code says which step went wrong.
function Ask([string]$What) { $it = Start-Process $guard -ArgumentList "$What `"$app`"" -PassThru -WindowStyle Hidden; [void]$it.Handle; if ($it.WaitForExit(70000)) { $it.ExitCode } else { $it.Kill(); -1 } }
$code = 1
try {
    if (-not (Test-Ready)) { $code = 2; throw 'old' }
    Remove-NetFirewallRule -Name $id -ErrorAction SilentlyContinue
    $before = Get-Others (Read-Rules)
    [void](New-NetFirewallRule -Name $id -DisplayName 'Alefwall check' -Direction Inbound -Action Allow -Program $app -Protocol TCP -LocalPort 50999 -Profile Private)
    $steps = @(
        { (Get-Ours) -eq 'on' }
        { (Ask '--stop-devices') -eq 0 }
        { (Get-Ours) -eq 'off' }
        { (Get-Others (Read-Rules)) -eq $before }
        { @(& $guard --stopped-devices) -contains $app }
        { (Ask '--stop-devices') -eq 12 }
        { (Ask '--allow-devices') -eq 0 }
        { (Get-Ours) -eq 'on' }
        { (Ask '--allow-devices') -eq 12 }
        { (Ask '--stop-devices') -eq 0 }
        # Gone meanwhile: nothing comes back, and it is forgotten.
        { Remove-NetFirewallRule -Name $id; (Ask '--allow-devices') -eq 12 }
        { (Get-Ours) -eq 'gone' }
        { @(& $guard --stopped-devices) -notcontains $app }
        { (Get-Others (Read-Rules)) -eq $before }
    )
    $code = 0
    for ($i = 0; $i -lt $steps.Count; $i++) { if (-not (& $steps[$i])) { $code = 10 + $i; break } }
} catch { } finally {
    Remove-NetFirewallRule -Name $id -ErrorAction SilentlyContinue
    if ((Get-Ours) -ne 'gone') { $code = 97 }
}
exit $code
