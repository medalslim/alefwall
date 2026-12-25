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
function New-Source([string]$Text) {
    [void][IO.Directory]::CreateDirectory($from)
    $lines = foreach ($name in $Files) { [IO.File]::WriteAllText("$from\$name", "$Text $name"); "$((Get-Hash "$from\$name").ToLower()) *$name" }
    [IO.File]::WriteAllLines("$from\sha256.txt", [string[]]$lines)
}
function Get-Text { if (Test-There "$to\alefwall.exe") { ($Files | ForEach-Object { ([IO.File]::ReadAllText("$to\$_") -split ' ')[0] } | Sort-Object -Unique) -join ',' } else { 'none' } }
function Get-Rest { (@([IO.Directory]::GetFileSystemEntries("$root\Practice")) | ForEach-Object { [IO.Path]::GetFileName($_) } | Sort-Object) -join ',' }
# The whole way, as a person starts it, in programs of their own.
function Run([string]$What) {
    $script:said = & "$System\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File $script -Action $What -Target $to -From $from
    $LASTEXITCODE
}
# Only the part that changes something, so that a test can make a step fail.
function Part([string]$What) { Invoke-Part $What $to $from @(Get-Content "$from\sha256.txt" | ForEach-Object { $_.Substring(0, 64).ToUpperInvariant() }) }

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

    # Files that are not the tested ones.
    [IO.File]::AppendAllText("$from\alefwall-counter.exe", 'x')
    Check 'a changed file is refused before anything' "$(Run Add) $(Get-Text) $(Get-Rest)" '5 two Alefwall'
    Check 'and again while copying' "$(Part Add) $(Get-Text) $(Get-Rest)" '5 two Alefwall'
    New-Source 'three'
    $order = Get-Order $script 'Add' $to $from @('a', 'b', 'c', 'd')
    $changed = "$root\changed.ps1"; Copy-Item $script $changed; $other = Get-Order $changed 'Add' $to $from @('a', 'b', 'c', 'd'); [IO.File]::AppendAllText($changed, "`n# x")
    Check 'wrong hashes copy nothing' "$(Invoke-Order $order $false) $(Get-Text) $(Get-Rest)" '5 two Alefwall'
    Check 'a changed script does not run' "$(Invoke-Order $other $false) $(Get-Text)" '5 two'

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
    $listed = @(Get-Content "$from\sha256.txt" | ForEach-Object { $_.Substring(0, 64).ToUpperInvariant() })
    $code = 0; try { Add-Copy $to $from $listed $true } catch { $code = Get-Code $_ }
    Check 'without administrator rights nothing stays' "$code $(Get-Rest)" '6 '
    $own = ${function:Set-Owner}; function Set-Owner($Path) { }
    $code = 0; try { Add-Copy $to $from $listed $true } catch { $code = Get-Code $_ }
    Check 'files that people can change are taken away again' "$code $(Get-Rest)" '7 '
    ${function:Set-Owner} = $own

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
    Check 'an installed copy is not replaced' "$(Run Add) $(Part Add) $(@([IO.Directory]::GetFiles($to)).Count)" '10 10 5'
    Check 'and not removed' "$(Run Remove) $(Part Remove) $(@([IO.Directory]::GetFiles($to)).Count)" '10 10 5'
    [IO.File]::Delete("$to\unins000.exe"); [void](Run Remove)
    $installer = [IO.File]::ReadAllText("$PSScriptRoot\installer.iss")
    Check 'the installer knows the same data files' ($installer.Contains("'$($DataFiles -join '|')'")) $true
    Check 'and all our programs' (@($Files | Where-Object { -not $installer.Contains("}\$_`"; DestDir: `"{app}`"") }).Count) 0
    Check 'and the same counting session' ($installer.Contains("`"$Session`" -ets")) $true

    # Still open.
    Check 'adding again' (Run Add) 0
    Copy-Item "$System\ping.exe" "$to\alefwall-counter.exe" -Force
    $open = Start-Process "$to\alefwall-counter.exe" -ArgumentList '-n', '60', '127.0.0.1' -PassThru -WindowStyle Hidden
    try {
        Start-Sleep -Milliseconds 500
        Check 'not removed while open' "$(Run Remove) $(@([IO.Directory]::GetFiles($to)).Count)" '2 4'
        Check 'not replaced while open' "$(Run Add) $(@([IO.Directory]::GetFiles($to)).Count) $(Get-Rest)" '2 4 Alefwall'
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
        Check "and nothing behind it changes" ((($Files | ForEach-Object { [IO.File]::ReadAllText("$else\$_") }) -join ',') + " $(@([IO.Directory]::GetFileSystemEntries($else)).Count)") 'keep,keep,keep,keep 4'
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

    Check 'other folders under Program Files are refused' (Invoke-Part 'Remove' (Join-Path $common 'Alefwall') '' @('')) 3
    Check 'the real folder is as it was' (Test-There $real) $before
} finally {
    foreach ($link in $to, "$to.new", "$to.old") { if ((Test-There $link) -and (Test-Link $link)) { [IO.Directory]::Delete($link) } }
    if (Test-There $root) { [IO.Directory]::Delete($root, $true) }
}
"$($all - $bad) of $all as wanted"
exit [int]($bad -gt 0)
