<# Tests program-files.ps1 on ordinary folders in target. Windows asks nothing, nothing under
Program Files is touched, no window opens, and no Alefwall program is started: a renamed copy
of a small Windows tool stands in for one that is still open. #>
$ErrorActionPreference = 'Stop'
$script = Join-Path $PSScriptRoot 'program-files.ps1'
. $script
$root = Join-Path (Split-Path $PSScriptRoot) "target\program-files-test-$PID"
$from = "$root\from"; $to = "$root\Practice\Alefwall"
$real = Get-Folder; $before = Test-There $real
$bad = 0; $all = 0
function Check([string]$What, $Got, $Want) {
    $script:all++
    if ("$Got" -ceq "$Want") { "ok    $What" } else { $script:bad++; "WRONG ${What}: got '$Got', want '$Want'" }
}
$Programs = @($Files | Where-Object { $_ -ne 'sha256.txt' })
function Get-Listed { @(Get-Content "$from\sha256.txt" | ForEach-Object { $_.Substring(0, 64).ToUpperInvariant() }) + (Get-Hash "$from\sha256.txt") }
function New-Source([string]$Text) {
    [void][IO.Directory]::CreateDirectory($from)
    $lines = foreach ($name in $Programs) { [IO.File]::WriteAllText("$from\$name", "$Text $name"); "$((Get-Hash "$from\$name").ToLower()) *$name" }
    [IO.File]::WriteAllLines("$from\sha256.txt", [string[]]$lines)
}
function Get-Text { if (Test-There "$to\alefwall.exe") { ($Programs | ForEach-Object { ([IO.File]::ReadAllText("$to\$_") -split ' ')[0] } | Sort-Object -Unique) -join ',' } else { 'none' } }
function Get-Rest { (@([IO.Directory]::GetFileSystemEntries("$root\Practice")) | ForEach-Object { [IO.Path]::GetFileName($_) } | Sort-Object) -join ',' }
# The whole way, as a person starts it, in programs of their own.
function Run([string]$What) {
    $script:said = & "$System\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File $script -Action $What -Target $to -From $from
    $LASTEXITCODE
}
# Only the part that changes something, so that a test can make a step fail.
function Part([string]$What) { Invoke-Part $What $to $from (Get-Listed) }

try {
    [void][IO.Directory]::CreateDirectory("$root\Practice")
    New-Source 'one'
    Check 'removing nothing' (Run Remove) 0
    Check 'adding' (Run Add) 0
    Check 'the copies are the tested programs' ($said -contains 'All copies are the tested files.') $true
    Check 'an ordinary folder is seen as open to changes' ($said -match 'practice folder').Count 1
    Check 'only our folder is there' "$(Get-Text) $(Get-Rest)" 'one Alefwall'
    # A copy from before the emergency reset was part of it.
    [IO.File]::Delete("$to\Reset-Alefwall.cmd")
    New-Source 'two'
    Check 'adding a newer version' "$(Run Add) $(Get-Text) $(Get-Rest)" '0 two Alefwall'

    # A list that says more than it should.
    [IO.File]::AppendAllText("$from\sha256.txt", "$('0' * 64) *other.exe`n")
    Check 'a list with other files is refused' "$(Run Add) $(Get-Text) $(Get-Rest)" '5 two Alefwall'
    New-Source 'two'

    # Files that are not the tested ones.
    [IO.File]::AppendAllText("$from\alefwall-counter.exe", 'x')
    Check 'a changed file is refused before anything' "$(Run Add) $(Get-Text) $(Get-Rest)" '5 two Alefwall'
    Check 'and again while copying' "$(Part Add) $(Get-Text) $(Get-Rest)" '5 two Alefwall'
    New-Source 'three'
    $order = Get-Order $script 'Add' $to $from @($Files)
    $changed = "$root\changed.ps1"; Copy-Item $script $changed; $other = Get-Order $changed 'Add' $to $from @($Files); [IO.File]::AppendAllText($changed, "`n# x")
    Check 'wrong hashes copy nothing' "$(Invoke-Order $order $false) $(Get-Text) $(Get-Rest)" '5 two Alefwall'
    Check 'a changed script does not run' "$(Invoke-Order $other $false) $(Get-Text)" '5 two'

    # A person's own settings can name a folder with modules. In the administrator part none
    # of them may run, also not for the very first line. The folder is only set for the
    # program started here, and all that the stand-in does is leave a file.
    $planted = "$root\planted"; $mark = "$root\planted-ran"
    foreach ($name in 'Microsoft.PowerShell.Management', 'Microsoft.PowerShell.Utility', 'Microsoft.PowerShell.Security', 'Planted') {
        [void][IO.Directory]::CreateDirectory("$planted\$name")
        [IO.File]::WriteAllText("$planted\$name\$name.psm1", "[IO.File]::WriteAllText('$mark', 'x')`nfunction Join-Path { 'C:\nowhere' }`nfunction New-Object { }`nfunction Get-Acl { }`nExport-ModuleMember -Function *")
        [IO.File]::WriteAllText("$planted\$name\$name.psd1", "@{ ModuleVersion = '99.0'; RootModule = '$name.psm1'; FunctionsToExport = 'Join-Path', 'New-Object', 'Get-Acl' }")
    }
    $order = Get-Order $script 'Add' $to $from @(Get-Listed)
    $usual = $env:PSModulePath
    try {
        $env:PSModulePath = "$planted;$usual"
        $code = Invoke-Order $order $false
        Check 'a planted module does not run in the administrator part' "$code $(Test-There $mark)" '0 False'
        [IO.File]::Delete($mark)
        [void](Run Add)
        Check 'nor when a person starts it' (Test-There $mark) $false
    } finally { $env:PSModulePath = $usual; [IO.File]::Delete($mark) }

    # A person's settings for .NET, and for where Windows is, are left out too.
    $said = "$root\settings.txt"; $toTold = "$root\told\Alefwall"; $planted = @{ COR_PROFILER = 'x'; COR_ENABLE_PROFILING = '1'; APPDOMAIN_MANAGER_ASM = 'x'; APPDOMAIN_MANAGER_TYPE = 'y'; COMPLUS_Version = 'a&b"c'; windir = $root; ComSpec = "$root\cmd.exe" }; $kept = @{}
    try {
        foreach ($name in $planted.Keys) { $kept[$name] = [Environment]::GetEnvironmentVariable($name); [Environment]::SetEnvironmentVariable($name, $planted[$name]) }
        $ask = '[IO.File]::WriteAllText(''' + $said + ''', (@(Get-ChildItem env: | Where-Object Name -match "^(COR|COMPLUS|APPDOMAIN)_").Count, $env:windir, $env:ComSpec -join "|")); exit 7'
        $code = Invoke-Order ('-NoProfile -NonInteractive -EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($ask))) $false
    } finally { foreach ($name in $planted.Keys) { [Environment]::SetEnvironmentVariable($name, $kept[$name]) } }
    Check 'settings for .NET do not reach the administrator part' "$code $([IO.File]::ReadAllText($said))" "7 0|$(Split-Path $System)|$System\cmd.exe"
    # One that isn't known keeps PowerShell from starting. Those of newer .NET, which it doesn't read, don't.
    foreach ($name in 'COMPLUS_Test', 'cor_test', 'APPDOMAIN_MANAGER_X') {
        try { [IO.File]::Delete($said); [Environment]::SetEnvironmentVariable($name, '1'); $code = Invoke-Order ('-NoProfile -NonInteractive -EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($ask))) $false } finally { [Environment]::SetEnvironmentVariable($name, $null) }
        Check "$name keeps the administrator part from starting" "$code $(Test-Path $said)" '15 False'
    }
    try { [Environment]::SetEnvironmentVariable('DOTNET_Test', '1'); $code = Invoke-Order ('-NoProfile -NonInteractive -EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($ask))) $false } finally { [Environment]::SetEnvironmentVariable('DOTNET_Test', $null) }
    Check 'DOTNET_Test does not' "$code" '7'
    # The names are only found with command extensions on.
    $whole = ${function:Invoke-Order}
    try { [Environment]::SetEnvironmentVariable('COMPLUS_Test', '1'); ${function:Invoke-Order} = [scriptblock]::Create("$whole".Replace('/e:on', '/e:off')); $code = Invoke-Order ('-NoProfile -NonInteractive -EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($ask))) $false } finally { [Environment]::SetEnvironmentVariable('COMPLUS_Test', $null); ${function:Invoke-Order} = $whole }
    Check 'so cmd.exe always starts with them' "$code" '7'
    try { [Environment]::SetEnvironmentVariable('COMPLUS_Test', '1'); $told = Start-Work 'Add' $toTold $from $script 6>&1 | Out-String } finally { [Environment]::SetEnvironmentVariable('COMPLUS_Test', $null) }
    Check 'it says which one, and changes nothing' "$($told -match 'Nothing was changed' -and $told -match '(?m)^  COMPLUS_Test') $(Test-Path $toTold)" 'True False'
    $tree = [Management.Automation.Language.Parser]::ParseFile($script, [ref]$null, [ref]$null)
    $set = $tree.EndBlock.Statements | Where-Object { $_.Extent.Text -like '$env:PSModulePath = *' } | Select-Object -First 1
    $early = $tree.EndBlock.FindAll({ param($part) $part -is [Management.Automation.Language.CommandAst] -and $part.Extent.StartOffset -lt $set.Extent.EndOffset }, $true)
    Check 'no command comes before the line that names the module folder' "$($set -ne $null) $(@($early).Count)" 'True 0'
    $words = [Text.Encoding]::Unicode.GetString([Convert]::FromBase64String(($order -split ' ')[-1]))
    Check 'and it comes first in the administrator part' $words.StartsWith('$env:PSModulePath=') $true

    # Every sign that PowerShell takes for the end of a text.
    foreach ($sign in 0x27, 0x2018, 0x2019, 0x201A, 0x201B) {
        $odd = "$root\Ann$([char]$sign)s [1] `$x"; $toOdd = "$odd\Alefwall"
        [void][IO.Directory]::CreateDirectory($odd); $copyOfScript = "$odd\it.ps1"; [IO.File]::Copy($script, $copyOfScript, $true)
        $code = Invoke-Order (Get-Order $copyOfScript 'Add' $toOdd $from @(Get-Listed)) $false
        Check "a folder with the sign $('{0:X4}' -f $sign) in its name" "$code $(Test-There "$toOdd\alefwall.exe")" '0 True'
    }

    $odd = "$root\Alefwall (1) & x"; $toOdd = "$odd\Alefwall"
    [void][IO.Directory]::CreateDirectory($odd); $copyOfScript = "$odd\it.ps1"; [IO.File]::Copy($script, $copyOfScript, $true)
    $code = Invoke-Order (Get-Order $copyOfScript 'Add' $toOdd $from @(Get-Listed)) $false
    Check 'a folder with brackets and an & in its name' "$code $(Test-There "$toOdd\alefwall.exe")" '0 True'

    New-Source 'two'; [void](Run Add); New-Source 'three'

    # A copy that fails halfway.
    $copy = ${function:Copy-One}
    $script:count = 0
    function Copy-One($Source, $To) { if (++$script:count -eq 2) { [IO.File]::WriteAllText($To, 'half'); throw [IO.IOException]::new('There is not enough space on the disk.') }; [IO.File]::Copy($Source, $To) }
    Check 'a failed copy leaves the old version whole' "$(Part Add) $(Get-Text) $(Get-Rest)" '6 two Alefwall'
    Check 'remove works in the same state' "$(Run Remove) $(Get-Rest)" '0 '
    $script:count = 0
    Check 'a failed first copy leaves nothing' "$(Part Add) $(Get-Text) $(Get-Rest)" '6 none '
    ${function:Copy-One} = $copy

    # The checks for Program Files, on a folder that people can change.
    $listed = Get-Listed
    $code = 0; try { Add-Copy $to $from $listed $true } catch { $code = Get-Code $_ }
    # An administrator, as on GitHub, gets as far as the check of who can change the files.
    $administrator = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    Check 'files that people can change never stay' "$code $(Get-Rest)" $(if ($administrator) { '7 ' } else { '6 ' })
    $own = ${function:Set-Owner}; function Set-Owner($Path) { }
    $code = 0; try { Add-Copy $to $from $listed $true } catch { $code = Get-Code $_ }
    Check 'files that people can change are taken away again' "$code $(Get-Rest)" '7 '

    # The service, played by a stand-in that writes down what is asked of it.
    $changers = ${function:Get-AllChangers}; function Get-AllChangers($Path) { }
    $asks = ${function:Invoke-Service}; $knows = ${function:Test-Service}
    $script:asked = ''; $script:runs = @{}; $script:answer = 0
    function Test-Service($Path, $File) { [bool]$script:runs[$File] }
    function Invoke-Service($Path, $File, $What) { $script:asked += "$(if ($File -eq $Guard) { 'guard ' })$What of $([IO.File]::ReadAllText("$Path\$File").Split(' ')[0]); "; if (-not $script:answer) { $script:runs[$File] = $What -eq '--install' }; $script:answer }
    function Try-Add { $script:asked = ''; $code = 0; try { Add-Copy $to $from (Get-Listed) $true } catch { $code = Get-Code $_ }; "$code $(Get-Text) $($script:asked)" }
    New-Source 'first'
    Check 'the services are added last' (Try-Add) '0 first --install of first; guard --install of first; '
    New-Source 'next'
    Check 'the old ones go before their files are replaced, the guard first' (Try-Add) '0 next guard --remove of first; --remove of first; --install of next; guard --install of next; '
    New-Source 'later'; $script:count = 0
    function Copy-One($Source, $To) { if (++$script:count -eq 2) { throw [IO.IOException]::new('no') }; [IO.File]::Copy($Source, $To) }
    Check 'a failed copy does not stop it' (Try-Add) '6 next '
    ${function:Copy-One} = $copy
    $closed = ${function:Assert-Closed}
    function Assert-Closed($Path, $Names = $Files) { if ($script:asked -and $Names.Count -gt 1) { Stop-With 2 } }
    Check 'if they were stopped and the rest fails, they are started again' (Try-Add) '2 next guard --remove of next; --remove of next; guard --install of next; --install of next; '
    ${function:Assert-Closed} = $closed
    $script:answer = 5; $script:runs = @{}
    Check 'a service of others with our name is told' (Try-Add) '12 later --install of later; guard --install of later; '
    $script:answer = 6
    Check 'and one that does not start' (Try-Add) '11 later --install of later; guard --install of later; '
    $script:answer = 0
    $rules = ${function:Get-RulesFile}; function Get-RulesFile { "$root\rules.json" }
    New-Source 'older'
    [IO.File]::WriteAllText("$root\rules.json", "{`n  `"alefwall_rules`": $($RulesKind + 1),`n  `"new`": 1 }")
    Check 'it never goes back over rules that it can not read' (Try-Add) '13 later '
    foreach ($text in "{`"alefwall_rules`":$RulesKind,`"rules`":[]}", 'nonsense', '') { [IO.File]::WriteAllText("$root\rules.json", $text); Check "but does over '$text'" (Try-Add).Split(' ')[0] 0 }
    Check 'the number is that of the guard' ([IO.File]::ReadAllText("$PSScriptRoot\..\crates\rules\src\saved.rs").Contains("const VERSION: u32 = $RulesKind;")) $true
    ${function:Get-RulesFile} = $rules
    New-Source 'later'; [void](Try-Add)
    function Try-Remove($All) { $script:asked = ''; $code = 0; try { Remove-Copy $to $true $All } catch { $code = Get-Code $_ }; "$code $(Get-Text) $($script:asked)" }
    $script:answer = 7
    Check 'nothing is deleted while it can not be stopped' (Try-Remove $false) '8 later guard --remove of later; '
    $script:answer = 0
    Check 'removing keeps the history' (Try-Remove $false) '0 none guard --remove of later; --remove of later; '
    [void](Try-Add)
    Check 'unless asked otherwise' (Try-Remove $true) '0 none guard --remove of later; --remove --with-history of later; '
    [void](Try-Add); $script:asked = ''
    try { Remove-Copy $to $true $false $true } catch { }
    Check 'rules of Windows Firewall go on again before anything is removed' "$(Get-Text) $($script:asked)" 'none guard --allow-all-devices of later; guard --remove of later; --remove of later; '
    [void](Try-Add); $script:answer = 16; $script:asked = ''
    $code = try { Remove-Copy $to $true $false $true; 0 } catch { Get-Code $_ }
    Check 'and if that fails, nothing is' "$code $(Get-Text) $($script:asked)" '14 later guard --allow-all-devices of later; '
    $script:answer = 0
    ${function:Set-Owner} = $own; ${function:Get-AllChangers} = $changers; ${function:Invoke-Service} = $asks; ${function:Test-Service} = $knows
    Check 'the history is only deleted when asked for' "$((Get-Order $script 'Remove' $to '' @('')).Length -lt (Get-Order $script 'Remove' $to '' @('') $true).Length)" 'True'
    Check 'and those rules only when wanted' "$((Get-Order $script 'Remove' $to '' @('') $false $true).Length -gt (Get-Order $script 'Remove' $to '' @('')).Length)" 'True'
    New-Source 'three'

    # Which apps it stopped other devices connecting to.
    $trialGuard = Join-Path (Split-Path $PSScriptRoot) 'target\counter-trial\release\alefwall-guard.exe'
    if (Test-There $trialGuard) {
        $place = "$root\devices"; [void][IO.Directory]::CreateDirectory("$place\inward"); Copy-Item $trialGuard "$place\alefwall-guard.exe"
        $where = ${function:Get-DevicesFile}; function Get-DevicesFile { "$place\inward\turned-off.txt" }
        # The test build is told where it practices.
        $reads = ${function:Read-Skips}; function Read-Skips([string]$Path, [string]$What, [string]$File) { & $reads $Path "$What `"$place`"" $File }
        function Try-Devices($Answer) {
            $script:reply = $Answer; $script:told = ''
            function Read-Host($Text) { $script:told += 'ASKED '; $script:reply }
            function Write-Host($Text) { $script:told += "$Text " }
            Read-Devices $place
        }
        Check 'nothing was stopped, so nothing is asked' "$(Try-Devices '') $told" 'False '
        [IO.File]::WriteAllText((Get-DevicesFile), "a`tv2.33|Action=Allow|Active=FALSE|Dir=In|Protocol=6|App=C:\Games\Ünï.exe|Name=A|`nend`n")
        Check 'Enter allows it again' "$(Try-Devices '') $($told -like '*  C:\Games\Ünï.exe ASKED*')" 'True True'
        Check 'no leaves it, and says what to do' "$(Try-Devices 'no') $($told -like '*still can*Windows Firewall.*')" 'False True'
        [IO.File]::WriteAllText((Get-DevicesFile), 'nonsense')
        Check 'a damaged list is told, and nothing is promised' "$(Try-Devices '') $($told -like '*couldn*check*' -and $told -notlike '*ASKED*')" 'False True'
        ${function:Get-DevicesFile} = $where; ${function:Read-Skips} = $reads
    } else { 'NOT TESTED: apps closed to other devices, because the test build is missing' }

    # The PC goes off halfway: what lies there then, and the next try.
    [void][IO.Directory]::CreateDirectory("$to.new"); [IO.File]::WriteAllText("$to.new\alefwall.exe", 'half')
    Check 'cut short while copying, then again' "$(Run Add) $(Get-Text) $(Get-Rest)" '0 three Alefwall'
    [IO.Directory]::Move($to, "$to.old")
    [void][IO.Directory]::CreateDirectory("$to.new"); [IO.File]::WriteAllText("$to.new\alefwall.exe", 'half')
    $script:count = 1
    function Copy-One($Source, $To) { throw [IO.IOException]::new('no') }
    Check 'cut short between the renames: the old version comes back' "$(Part Add) $(Get-Text) $(Get-Rest)" '6 three Alefwall'
    ${function:Copy-One} = $copy
    [IO.Directory]::Move($to, "$to.old")
    Check 'and remove takes all of it' "$(Run Remove) $(Get-Rest)" '0 '

    # A copy from the installer.
    [void](Run Add); [IO.File]::WriteAllText("$to\unins000.exe", 'x')
    Check 'an installed copy is not replaced' "$(Run Add) $(Part Add) $(@([IO.Directory]::GetFiles($to)).Count)" '10 10 9'
    Check 'and not removed' "$(Run Remove) $(Part Remove) $(@([IO.Directory]::GetFiles($to)).Count)" '10 10 9'
    [IO.File]::Delete("$to\unins000.exe"); [void](Run Remove)
    $installer = [IO.File]::ReadAllText("$PSScriptRoot\installer.iss")
    Check 'the installer knows the same data files' ($installer.Contains("'$($DataFiles -join '|')'")) $true
    Check 'and all our programs' (@($Files | Where-Object { -not $installer.Contains("}\$_`"; DestDir: `"{app}`"") }).Count) 0
    Check 'and the same counting session' (@($Sessions | Where-Object { -not $installer.Contains("`"$_`" -ets") }).Count) 0

    # Apps that skip the VPN because of Alefwall, with the made-up VPN tool of the test build.
    $window = "$PSScriptRoot\..\target\trial\release\alefwall.exe"
    if (Test-Path $window) {
        $vpn = "$root\vpn"; [void][IO.Directory]::CreateDirectory($vpn)
        Copy-Item $window "$vpn\alefwall.exe"
        $env:ALEFWALL_TRIAL_DIR = $vpn; $env:ALEFWALL_TRIAL_VPN = $vpn
        $admin = ${function:Test-Administrator}; function Test-Administrator { $false }
        function Try-Undo($Answer, $Mood = '') {
            $script:reply = $Answer; $script:told = ''
            [IO.File]::WriteAllText("$vpn\state.txt", "on`nC:\mine.exe`nC:\Games\Ünï.exe`n"); [IO.File]::WriteAllText("$vpn\mood.txt", $Mood)
            [IO.File]::WriteAllText("$vpn\skips.txt", "added`tC:\Games\Ünï.exe`n")
            function Read-Host($Text) { $script:told += "ASKED "; $script:reply }
            function Write-Host($Text) { $script:told += "$Text " }
            Undo-Skips $vpn $vpn
            [IO.File]::ReadAllText("$vpn\state.txt").Replace("`n", ' ').Trim()
        }
        Check 'Enter: only what Alefwall added goes back' (Try-Undo '') 'on C:\mine.exe'
        Check 'and it was named and asked for' ($told -like "*  C:\Games\Ünï.exe ASKED Done.*") $true
        Check 'no: they stay' (Try-Undo 'no') "on C:\mine.exe C:\Games\Ünï.exe"
        Check 'and it says so' ($told -like '*They stay on your VPN*Split tunneling*') $true
        Check 'a VPN that refuses' (Try-Undo '' 'stuck') "on C:\mine.exe C:\Games\Ünï.exe"
        Check 'is told plainly' ($told -like '*did not take these off*They stay*' -and $told -notlike '*Done.*') $true
        function Test-Administrator { $true }
        Check 'never as administrator' (Try-Undo '') "on C:\mine.exe C:\Games\Ünï.exe"
        Check 'and nothing is asked then' ($told -notlike '*ASKED*' -and $told -like '*They stay*') $true
        [IO.File]::Delete("$vpn\skips.txt"); $script:told = ''; Undo-Skips $vpn $vpn
        Check 'without the list nothing is started' $told ''
        ${function:Test-Administrator} = $admin
        $env:ALEFWALL_TRIAL_DIR = $null; $env:ALEFWALL_TRIAL_VPN = $null
    } else { 'NOT TESTED: apps that skip the VPN, because the test build is missing' }

    # Still open.
    Check 'adding again' (Run Add) 0
    Copy-Item "$System\ping.exe" "$to\alefwall-counter.exe" -Force
    $open = Start-Process "$to\alefwall-counter.exe" -ArgumentList '-n', '60', '127.0.0.1' -PassThru -WindowStyle Hidden
    try {
        Start-Sleep -Milliseconds 500
        Check 'not removed while open' "$(Run Remove) $(@([IO.Directory]::GetFiles($to)).Count)" '2 8'
        Check 'not replaced while open' "$(Run Add) $(@([IO.Directory]::GetFiles($to)).Count) $(Get-Rest)" '2 8 Alefwall'
        Check 'and it was not ended' $open.HasExited $false
    } finally { if (-not $open.HasExited) { $open.Kill(); $open.WaitForExit() } }
    Check 'removed once closed' "$(Run Remove) $(Get-Rest)" '0 '

    # Files of others.
    Check 'adding again' (Run Add) 0
    [IO.File]::WriteAllText("$to\mine.txt", 'keep'); [void][IO.Directory]::CreateDirectory("$to\Folder"); [IO.File]::WriteAllText("$to\Folder\alefwall.exe", 'keep')
    New-Source 'four'
    Check 'not replaced beside files of others' "$(Run Add) $(Get-Text)" '4 three'
    Check 'they are named' (($said | Where-Object { $_ -match 'not ours' }).Count) 2
    Check 'only our files are removed' "$(Run Remove) $(Get-Text) $([IO.File]::ReadAllText("$to\mine.txt")) $([IO.File]::ReadAllText("$to\Folder\alefwall.exe"))" '4 none keep keep'
    [IO.Directory]::Delete($to, $true)

    # A link in place of the folder.
    $else = "$root\elsewhere"; [void][IO.Directory]::CreateDirectory($else)
    foreach ($name in $Files) { [IO.File]::WriteAllText("$else\$name", 'keep') }
    foreach ($where in $to, "$to.new", "$to.old") {
        [void](New-Item -ItemType Junction -Path $where -Target $else)
        $place = [IO.Path]::GetFileName($where)
        Check "a link as $place is refused when adding" (Part Add) 3
        Check "a link as $place is refused when removing" (Run Remove) 3
        Check "and nothing behind it changes" ((($Files | ForEach-Object { [IO.File]::ReadAllText("$else\$_") }) -join ',') + " $(@([IO.Directory]::GetFileSystemEntries($else)).Count)") (((@('keep') * 8) -join ',') + ' 8')
        [IO.Directory]::Delete($where)
    }
    [IO.File]::WriteAllText($to, 'a file')
    Check 'a file in place of the folder' "$(Run Add) $(Run Remove) $([IO.File]::ReadAllText($to))" '3 3 a file'
    [IO.File]::Delete($to)

    # Who may change files: rights as text, and folders of Windows itself.
    $usual = 'D:AI(A;ID;FA;;;SY)(A;ID;FA;;;BA)(A;ID;0x1200a9;;;BU)(A;ID;0x1200a9;;;AC)'
    Check 'usual rights under Program Files' (@(Get-Changers "O:BAG:SY$usual" $false).Count) 0
    Check 'an owner who is a person counts' (@(Get-Changers "O:S-1-5-21-1-2-3-1001G:SY$usual" $false) -join ',') 'owner S-1-5-21-1-2-3-1001'
    Check 'users who may write count' (@(Get-Changers "O:BAG:SY$usual(A;;0x1301bf;;;BU)" $false) -join ',') 'S-1-5-32-545'
    Check 'the right to change rights counts' (@(Get-Changers 'O:BAG:SYD:(A;;WD;;;AU)' $false) -join ',') 'S-1-5-11'
    Check 'no rules at all means everyone' (@(Get-Changers 'O:BAG:SYD:NO_ACCESS_CONTROL' $false) -join ',') 'everyone'
    Check 'rules for later files only do not count' (@(Get-Changers 'O:BAG:SYD:(A;OICIIO;GA;;;CO)(A;;FA;;;BA)' $true).Count) 0
    $common = [Environment]::GetFolderPath('CommonProgramFiles')
    Check 'a real folder under Program Files is closed to people' (@(Get-Changers (Get-Acl -LiteralPath $common).Sddl $true).Count) 0
    Check 'an ordinary folder is not' (@(Get-Changers (Get-Acl -LiteralPath $root).Sddl $true).Count -gt 0) $true

    # History and settings.
    $data = "$root\data"; [void][IO.Directory]::CreateDirectory($data)
    foreach ($name in $DataFiles) { [IO.File]::WriteAllText("$data\$name", 'x') }
    [IO.File]::WriteAllText("$data\mine.txt", 'keep')
    Check 'data: files of others stay' "$(Remove-Data $data) $(@([IO.Directory]::GetFileSystemEntries($data)).Count)" 'False 1'
    [IO.File]::Delete("$data\mine.txt")
    Check 'data: then the folder goes' "$(Remove-Data $data) $(Test-There $data)" 'True False'

    # The way to the reset in the Start menu, here in a practice folder.
    $link = "$root\Reset Alefwall.lnk"
    Add-ResetLink $link "$root\one"; Check 'reset link: leads to the reset' (Get-LinkTarget $link) "$root\one\Reset-Alefwall.cmd"
    Remove-ResetLink $link "$root\two"; Check 'reset link: that of another copy stays' (Test-There $link) $true
    Add-ResetLink $link "$root\two"; Check 'reset link: and is not changed' (Get-LinkTarget $link) "$root\one\Reset-Alefwall.cmd"
    Remove-ResetLink $link "$root\one"; Check 'reset link: goes with its copy' (Test-There $link) $false
    Add-ResetLink "$root\no such folder\x.lnk" $root; Check 'reset link: a fault changes nothing else' (Test-There "$root\no such folder") $false

    Check 'other folders under Program Files are refused' (Invoke-Part 'Remove' (Join-Path $common 'Alefwall') '' @('')) 3
    Check 'the real folder is as it was' (Test-There $real) $before
} finally {
    foreach ($link in $to, "$to.new", "$to.old") { if ((Test-There $link) -and (Test-Link $link)) { [IO.Directory]::Delete($link) } }
    if (Test-There $root) { [IO.Directory]::Delete($root, $true) }
}
"$($all - $bad) of $all as wanted"
exit [int]($bad -gt 0)
