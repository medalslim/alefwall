<# A short check with Windows' real filters, about a minute. It leaves an installed Alefwall alone,
but blocking has to be off there meanwhile. It blocks only a test program of ours and, for some
seconds, winget. It doesn't restart any Windows service and doesn't touch Windows Firewall.

  -Kit    puts the files together. Changes nothing outside target.
  -Run    Windows asks once. Then everything is removed again.
  -Undo   Windows asks once. Only removes what -Run made.

Read it before -Run. The result goes to target\real-check\result.txt. #>
param([switch]$Kit, [switch]$Run, [switch]$Undo, [string]$Part = '', [string]$Sum = '', [string]$Top = '')
# First of all, and without any command: only Windows' own modules, also as administrator.
$env:PSModulePath = [IO.Path]::Combine([Environment]::GetFolderPath('System'), 'WindowsPowerShell\v1.0\Modules')
$ErrorActionPreference = 'Stop'
if (-not $Top) { $Top = [IO.Path]::GetDirectoryName($PSScriptRoot) }
$sys = [Environment]::GetFolderPath('System'); $shell = "$sys\WindowsPowerShell\v1.0\powershell.exe"
# Only administrators can write here.
$place = "$([Environment]::GetFolderPath('ProgramFiles'))\Alefwall real check"
$from = "$Top\target\real-check\kit"; $result = "$Top\target\real-check\result.txt"; $answer = "$Top\target\real-check\answer.txt"
$names = 'alefwall-probe.exe', 'alefwall-probe-2.exe', 'alefwall-recovery.exe'
$probe = "$place\alefwall-probe.exe"; $other = "$place\alefwall-probe-2.exe"; $tool = "$place\alefwall-recovery.exe"
$engine = 'AlefwallCheckEngine'; $one = 'AlefwallCheckOne'; $two = 'AlefwallCheckTwo'

function Get-Sum([byte[]]$Bytes) { [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($Bytes)).Replace('-', '') }
function Get-KitSum([string]$Folder) { ($names | ForEach-Object { Get-Sum ([IO.File]::ReadAllBytes("$Folder\$_")) }) -join '' }
function Run([string]$File, [string]$With = '', [int]$Seconds = 30) {
    $how = [Diagnostics.ProcessStartInfo]::new($File, $With); $how.UseShellExecute = $false; $how.CreateNoWindow = $true
    $how.RedirectStandardOutput = $true; $how.RedirectStandardError = $true
    $it = [Diagnostics.Process]::Start($how); $words = $it.StandardOutput.ReadToEndAsync(); $faults = $it.StandardError.ReadToEndAsync()
    if (-not $it.WaitForExit($Seconds * 1000)) { $it.Kill(); return @{ Code = -1; Words = 'took too long' } }
    @{ Code = $it.ExitCode; Words = ($words.Result + $faults.Result).Trim() }
}
# It ends with 0 also when it could not connect, so its own log has to tell: 0 went online, 1 could not.
function Try-Winget {
    $logs = "$env:LOCALAPPDATA\Packages\Microsoft.DesktopAppInstaller_8wekyb3d8bbwe\LocalState\DiagOutputDir"; $since = [DateTime]::Now
    [void](Run "$env:LOCALAPPDATA\Microsoft\WindowsApps\winget.exe" 'source update --name winget --disable-interactivity' 40)
    $log = Get-ChildItem $logs -Filter 'WinGet-*.log' | Where-Object { $_.LastWriteTime -ge $since } | Sort-Object LastWriteTime | Select-Object -Last 1
    if (-not $log) { return 'no log' }
    $words = [IO.File]::ReadAllText($log.FullName)
    # Windows' number for "no connection could be made".
    if ($words -match 'Failed to update source' -and $words -match '80072EFD') { 1 } elseif ($words -match 'Failed') { 'something else' } else { 0 }
}
# Written whole, and read once by the other side.
function Read-Once([string]$Path) { if ([IO.File]::Exists($Path)) { try { $words = [IO.File]::ReadAllText($Path); if ($words) { [IO.File]::Delete($Path); return $words } } catch { } } }

if ($Kit -or $Run) {
    Push-Location $Top
    try {
        & cargo build --quiet --release --offline --target-dir "$Top\target\real-check\build" -p alefwall-probe --features real-check
        if (-not $LASTEXITCODE) { & cargo build --quiet --release --offline --target-dir "$Top\target\real-check\build" -p alefwall-recovery }
        if ($LASTEXITCODE) { throw 'The programs could not be built, so nothing was started.' }
    } finally { Pop-Location }
    [void][IO.Directory]::CreateDirectory($from); $built = "$Top\target\real-check\build\release"
    [IO.File]::Copy("$built\alefwall-probe.exe", "$from\$($names[0])", $true); [IO.File]::Copy("$built\alefwall-probe.exe", "$from\$($names[1])", $true); [IO.File]::Copy("$built\alefwall-recovery.exe", "$from\$($names[2])", $true)
    if ($Kit) { "The kit is ready: $from"; exit 0 }
}

if (-not $Part) {
    if (-not $Run -and -not $Undo) { Get-Help $PSCommandPath; exit 2 }
    # The part with rights runs exactly this text, whatever happens to the file meanwhile.
    $quote = { param($Words) "'" + $Words.Replace("'", "''") + "'" }
    $start = '$b = [IO.File]::ReadAllBytes(' + (& $quote $PSCommandPath) + '); if ([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($b)).Replace(''-'', '''') -ne ''' + (Get-Sum ([IO.File]::ReadAllBytes($PSCommandPath))) + ''') { exit 99 }; ' +
        '. ([scriptblock]::Create([Text.Encoding]::UTF8.GetString($b))) -Top ' + (& $quote $Top) + $(if ($Run) { " -Part Run -Sum $(Get-KitSum $from)" } else { ' -Part Undo' })
    foreach ($old in $answer, $result) { [IO.File]::Delete($old) }
    try { $it = Start-Process $shell -Verb RunAs -WindowStyle Hidden -PassThru -ArgumentList "-NoProfile -ExecutionPolicy Bypass -Command $start" } catch { 'Windows was told No, or could not ask. Nothing was changed.'; exit 98 }
    [void]$it.Handle; $seen = ''; $done = ''
    # This part is a normal program. It does what a normal program should not be able to, and uses winget.
    do {
        $gone = $it.WaitForExit(200)
        try { if ([IO.File]::Exists("$place\log.txt")) { $now = [IO.File]::ReadAllText("$place\log.txt"); if ($now.Length -gt $seen.Length) { $seen = $now } } } catch { }
        try { $ask = if ([IO.File]::Exists("$place\ask.txt")) { [IO.File]::ReadAllText("$place\ask.txt") } } catch { $ask = '' }
        if ($ask -and $ask -ne $done) {
            $done = $ask; $number, $what, $rest = $ask -split ' ', 3
            $said = if ($what -eq 'delete') { (Run $probe "delete $rest").Words } else { Try-Winget }
            [IO.File]::WriteAllText("$answer.new", "$number $said"); [IO.File]::Delete($answer); [IO.File]::Move("$answer.new", $answer)
        }
    } until ($gone)
    $end = switch ($it.ExitCode) { 0 { 'All as it should be, and everything was removed.' } 97 { 'NOT EVERYTHING WAS REMOVED. Use -Undo.' } 96 { 'Nothing was started.' } 99 { 'The script was changed meanwhile. Nothing was started.' } default { "$($it.ExitCode) wrong. Everything was removed." } }
    [IO.File]::WriteAllText($result, "$seen$end"); "$seen$end"; exit $it.ExitCode
}

# From here on as administrator, without a window.
$bad = 0; $count = 0
function Say([string]$Words) { for ($i = 0; $i -lt 20; $i++) { try { [IO.File]::AppendAllText("$place\log.txt", "$([DateTime]::Now.ToString('HH:mm:ss'))  $Words`r`n"); return } catch { Start-Sleep -Milliseconds 50 } } }
function Check([string]$What, $Got, $Want) { if ("$Got" -ceq "$Want") { Say "ok    $What" } else { $script:bad++; Say "WRONG ${What}: got '$Got', want '$Want'" } }
function Try-It([string]$Program = $probe) { (Run $Program 'try').Words }
function Wait-Try([string]$Want) { for ($i = 0; $i -lt 10; $i++) { $got = Try-It; if ($got -eq $Want) { break }; Start-Sleep -Milliseconds 300 }; $got }
function Keys { (Run $probe 'keys').Words }
function Ours { $said = Run $tool; if ($said.Words -match 'No Alefwall firewall rules were found') { 0 } elseif ($said.Words -match 'rules found: (\d+)') { [int]$Matches[1] } else { $said.Words } }
function Vpn-Up { [bool]([Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() | Where-Object { $_.OperationalStatus -eq 'Up' -and [int]$_.NetworkInterfaceType -in 53, 23, 131 }) }
function Names { try { [bool](Resolve-DnsName example.com -Type A -DnsOnly -QuickTimeout) } catch { $false } }
function Wait-Said([string]$What, [int]$Seconds = 25) { for ($i = 0; $i -lt $Seconds * 20; $i++) { $said = Read-Once "$place\said-$What.txt"; if ($said) { return $said }; Start-Sleep -Milliseconds 50 }; 'no answer' }
function Order([string]$What) { [IO.File]::WriteAllText("$place\order.new", $What); [IO.File]::Move("$place\order.new", "$place\order.txt"); Wait-Said $What }
# What the other part does, as a normal program. Its answer is only compared.
function Normal([string]$What) {
    $script:count++; [IO.File]::WriteAllText("$place\ask.new", "$count $What"); [IO.File]::Delete("$place\ask.txt"); [IO.File]::Move("$place\ask.new", "$place\ask.txt")
    for ($i = 0; $i -lt 900; $i++) { try { $said = [IO.File]::ReadAllText($answer) } catch { $said = '' }; if ($said -match "^$count (.*)") { return $Matches[1].Trim() }; Start-Sleep -Milliseconds 50 }; 'no answer'
}
function Service-Try([string]$Name) { [void](Run "$sys\sc.exe" "start $Name"); Wait-Said $Name }
function Remove-All {
    foreach ($name in $engine, $one, $two) {
        $there = Get-CimInstance Win32_Service -Filter "Name='$name'"
        if ($there) { if ($there.ProcessId) { Stop-Process -Id $there.ProcessId -Force -ErrorAction SilentlyContinue }; [void](Run "$sys\sc.exe" "delete $name") }
    }
    foreach ($it in Get-Process -Name 'alefwall-probe*' -ErrorAction SilentlyContinue) { if ("$($it.Path)".StartsWith("$place\", 'OrdinalIgnoreCase')) { Stop-Process -Id $it.Id -Force -ErrorAction SilentlyContinue } }
    for ($i = 0; $i -lt 100 -and (Get-Service $engine, $one, $two -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 100 }
    -not (Get-Service $engine, $one, $two -ErrorAction SilentlyContinue)
}
function Remove-Folder {
    for ($i = 0; $i -lt 50 -and [IO.Directory]::Exists($place); $i++) {
        try { foreach ($file in [IO.Directory]::GetFiles($place)) { if ([IO.Path]::GetFileName($file) -match '^(alefwall-(probe|probe-2|recovery)\.exe|(block|log|new|order|ask|said-\w+)\.(txt|new))$') { [IO.File]::Delete($file) } }; [IO.Directory]::Delete($place, $false) } catch { Start-Sleep -Milliseconds 100 }
    }
    -not [IO.Directory]::Exists($place)
}

if ($Part -eq 'Undo') { $gone = Remove-All; if ((Remove-Folder) -and $gone) { exit 0 } else { exit 97 } }
if ([IO.Directory]::Exists($place) -or (Get-Service $engine, $one, $two -ErrorAction SilentlyContinue)) { exit 96 }
[void][IO.Directory]::CreateDirectory($place); $clean = $false
try {
    foreach ($name in $names) { [IO.File]::Copy("$from\$name", "$place\$name") }
    # Compared here, where nobody can exchange them any more.
    if ((Get-KitSum $place) -ne $Sum) { throw 'The files are not the ones that were put together.' }
    if ("$(Ours)" -ne '0') { throw 'Alefwall blocks something now. Turn blocking off first, and on again afterwards.' }
    $vpn = Vpn-Up
    foreach ($name in $one, $two) { [void](New-Service $name -BinaryPathName "`"$other`" service online $name" -StartupType Manual); [void](Run "$sys\sc.exe" "sidtype $name unrestricted") }
    $sid = [Security.Principal.NTAccount]::new("NT SERVICE\$one").Translate([Security.Principal.SecurityIdentifier]).Value
    [void](New-Service $engine -BinaryPathName "`"$probe`" service engine $sid" -StartupType Manual)
    $store = (Get-AppxPackage Microsoft.DesktopAppInstaller).InstallLocation
    [IO.File]::WriteAllLines("$place\block.txt", [string[]]@($probe, "$store\winget.exe", "$store\WindowsPackageManagerServer.exe"))

    Say '1. Before'
    Check 'the test program, both test services and winget are online' "$(Try-It) $(Service-Try $one) $(Service-Try $two) $(Normal 'winget')" 'Online Online Online 0'
    [void](Run "$sys\sc.exe" "start $engine"); Check 'the test engine is ready' (Wait-Said 'start') 'ready'

    Say '2. Real blocks'
    Check 'they are handed to Windows' (Order 'block') 'Ok(0)'
    Check 'the test program is stopped, another is not' "$(Wait-Try 'Stopped') $(Try-It $other)" 'Stopped Online'
    Check 'one service is stopped, the other in the same program is not' "$(Service-Try $one) $(Service-Try $two)" 'Stopped Online'
    Check 'the Store app winget is stopped' (Normal 'winget') 1
    Check 'names are still found, and the VPN is as it was' "$(Names) $(Vpn-Up)" "True $vpn"

    $most = Order 'time'; Say "      Putting all of them in anew takes $most ms at most."; Check 'that is quick' ([int]$most -lt 500) $true

    Say '3. Who may touch them'
    $locks = (Run $probe 'locks').Words; Check 'only Windows, administrators and the guard may' ($locks -match '^[1-9]\d* locked, 0 open') $true
    if ($locks -notmatch ' 0 open') { Say "      $locks" }
    $keys = Keys; $all = @($keys -split ' ').Count
    Check 'a normal program is refused each time' (Normal "delete $keys") ((@('5') * $all) -join ' ')
    Check 'and nothing is gone' ((Keys) -eq $keys) $true
    Check 'the guard finds just as many' (Order 'count') "Ok($all) true"

    Say '4. A change that goes wrong'
    Check 'it is reported' (Order 'half') 'Err(Windows(1))'
    Check 'the blocks from before are all there, and nothing new' "$((Keys) -eq $keys) $(Try-It)" 'True Stopped'

    Say '5. The connection to Windows is lost, as after a restart of its filtering service'
    Check 'it is noticed' (Order 'lose') 'false true'
    Check 'then nothing of ours is left' "$(Ours) $(Wait-Try 'Online')" '0 Online'
    Check 'and the blocks come back' "$(Order 'block') $(Wait-Try 'Stopped') $(@((Keys) -split ' ').Count)" "Ok(0) Stopped $all"

    Say '6. Ended by force in the middle of a change'
    # Found before, because Windows may answer such questions only after the change.
    $it = [Diagnostics.Process]::GetProcessById((Get-CimInstance Win32_Service -Filter "Name='$engine'").ProcessId); [void]$it.Handle
    Check 'it is in the middle' (Order 'crash') 'in the middle'
    $begin = [Diagnostics.Stopwatch]::StartNew(); $it.Kill(); $ended = $it.WaitForExit(15000)
    Check 'it was ended there, and not after it' "$ended $($begin.ElapsedMilliseconds -lt 10000) $([IO.File]::Exists("$place\said-crash.txt"))" 'True True False'
    Check 'nothing half done is left' "$(Wait-Try 'Online') $(Ours)" 'Online 0'

    Say '7. The emergency reset removes locked blocks'
    for ($i = 0; $i -lt 100 -and (Get-Service $engine).Status -ne 'Stopped'; $i++) { Start-Sleep -Milliseconds 100 }
    [void](Run "$sys\sc.exe" "start $engine"); [void](Wait-Said 'start')
    Check 'it blocks again' "$(Order 'block') $(Wait-Try 'Stopped')" 'Ok(0) Stopped'
    Check 'the reset removes all of it while the engine still runs' "$((Run $tool '--remove').Code) $(Ours) $(Wait-Try 'Online')" '0 0 Online'
    [void](Order 'end')
} catch { $bad++; Say "STOPPED: $($_.Exception.Message)" }
finally {
    try { $clean = Remove-All; if ([IO.File]::Exists($tool)) { Check 'nothing of ours is left in Windows' (Ours) 0 } } catch { $bad++; Say "STOPPED: $($_.Exception.Message)" }
    Say "$bad wrong"
    # The other part reads the log first.
    Start-Sleep -Milliseconds 1500
    $clean = (Remove-Folder) -and $clean
}
if (-not $clean) { exit 97 }
exit ([Math]::Min($bad, 90))
