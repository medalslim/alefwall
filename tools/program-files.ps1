<# Puts Alefwall's programs and its emergency reset in one folder under Program Files, or takes them away.
Counting data for each app needs that, because a program that is started as administrator
must not lie where ordinary programs can swap it. See docs/program-files.md.

  Add-Alefwall.cmd, Remove-Alefwall.cmd   what a person starts
  -Target <folder>                        practice on an ordinary folder: Windows asks nothing

It ends no program, and removes only our own files, by name, from a real folder. #>
param(
    [ValidateSet('Add', 'Remove', '')][string]$Action = '',
    [string]$Target = '',
    [string]$From = '',
    # Set only by this script itself, for the part that runs as administrator.
    [string]$Hashes = '',
    [switch]$Part
)
$ErrorActionPreference = 'Stop'
# Only Windows' own tools and modules, never ones a person's own settings point to.
$System = [Environment]::GetFolderPath('System')
$env:PSModulePath = Join-Path $System 'WindowsPowerShell\v1.0\Modules'
$Files = 'alefwall.exe', 'alefwall-counter.exe', 'alefwall-recovery.exe', 'Reset-Alefwall.cmd'
$Session = 'Alefwall data counter'
$DataFiles = 'history.txt', 'history.recent', 'history.days', 'groups.txt', 'settings.txt', 'settings.new', 'settings-damaged.txt', 'window.txt', 'window.new', 'log.txt', 'log-older.txt', 'opening'
# Why it stopped, as exit codes, because the administrator part has no window.
$Why = @{
    0 = 'Done.'
    2 = 'Alefwall is still open in that folder. Close it and try again.'
    3 = 'The folder is a link to another place, so it was left alone.'
    4 = 'There are other files in the folder, so it was left alone.'
    5 = 'The programs are not the ones that were tested. Nothing was copied.'
    6 = 'Copying did not work. Everything is as it was before.'
    7 = 'Other people or programs could change the copied files, so they were taken away again.'
    8 = 'The removal is not finished. Try again.'
    9 = 'You said no, so nothing was changed.'
    10 = 'This copy came with the installer, so it was left alone. Remove or update it in Settings, Apps, Installed apps.'
}
function Stop-With([int]$Code) { throw [InvalidOperationException]::new("STOP:$Code") }
function Get-Code($Problem) { if ("$($Problem.Exception.Message)" -match '^STOP:(\d+)$') { [int]$Matches[1] } else { 0 } }

function Get-Folder { Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Alefwall' }
function Test-There([string]$Path) { try { [void][IO.File]::GetAttributes($Path); $true } catch { $false } }
function Test-Link([string]$Path) { ([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::ReparsePoint) -ne 0 }
function Test-Folder([string]$Path) { ([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::Directory) -ne 0 }

# A real folder or nothing. A link would lead us to files that are not ours.
function Assert-Real([string]$Path) {
    if ((Test-There $Path) -and ((Test-Link $Path) -or -not (Test-Folder $Path))) { Stop-With 3 }
}
function Get-Others([string]$Path) {
    if (-not (Test-There $Path)) { return }
    foreach ($entry in [IO.Directory]::GetFileSystemEntries($Path)) {
        if ($Files -notcontains [IO.Path]::GetFileName($entry) -or (Test-Folder $entry) -or (Test-Link $entry)) { [IO.Path]::GetFileName($entry) }
    }
}
# What the installer leaves beside its programs.
function Test-Installed([string]$Path) { (Test-There $Path) -and [IO.Directory]::GetFiles($Path, 'unins*.exe').Count -gt 0 }
# Windows does not let anyone write to a program that is running. Asks that and changes nothing.
function Assert-Closed([string]$Path) {
    foreach ($name in $Files) {
        $file = Join-Path $Path $name
        if (-not (Test-There $file) -or (Test-Link $file) -or (Test-Folder $file)) { continue }
        try { [IO.File]::Open($file, 'Open', 'ReadWrite', 'None').Dispose() }
        catch [UnauthorizedAccessException] { if (([IO.File]::GetAttributes($file) -band 1) -eq 0) { Stop-With 2 } }
        catch [IO.IOException] { Stop-With 2 }
    }
}
function Get-Hash([string]$File) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::Open($File, 'Open', 'Read', 'Read')
    try { [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '') } finally { $stream.Dispose(); $sha.Dispose() }
}
# Contents only: no marks or rights of the old file come along.
function Copy-One([string]$Source, [string]$To) {
    $in = [IO.File]::Open($Source, 'Open', 'Read', 'Read')
    try {
        $out = [IO.File]::Open($To, 'CreateNew', 'Write', 'None')
        try { $in.CopyTo($out); $out.Flush($true) } finally { $out.Dispose() }
    } finally { $in.Dispose() }
}
# Our files by name, then the folder if nothing else is in it. Returns whether it is gone.
function Remove-Ours([string]$Path) {
    if (-not (Test-There $Path)) { return $true }
    Assert-Real $Path
    foreach ($name in $Files) {
        $file = Join-Path $Path $name
        if ((Test-There $file) -and -not (Test-Link $file) -and -not (Test-Folder $file)) { [IO.File]::Delete($file) }
    }
    if ([IO.Directory]::GetFileSystemEntries($Path).Count -eq 0) { [IO.Directory]::Delete($Path, $false) }
    -not (Test-There $Path)
}

# Who besides Windows and administrators may change something with these rights. An owner
# can always give himself rights, so the owner counts too.
function Get-Changers([string]$Sddl, [bool]$IsFolder) {
    $trusted = 'S-1-5-18', 'S-1-5-32-544', 'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464'
    # Write data or add a file, append or add a folder, write attributes, delete children,
    # delete, change rights, take over, and the general rights to write or do everything.
    $change = 0x2 -bor 0x4 -bor 0x10 -bor 0x40 -bor 0x100 -bor 0x10000 -bor 0x40000 -bor 0x80000 -bor 0x10000000 -bor 0x40000000
    $rights = [Security.AccessControl.RawSecurityDescriptor]::new($Sddl)
    if (-not $rights.Owner -or $trusted -notcontains $rights.Owner.Value) { "owner $($rights.Owner)" }
    if ($null -eq $rights.DiscretionaryAcl) { 'everyone'; return }
    foreach ($rule in $rights.DiscretionaryAcl) {
        # Only for things made later inside a folder. Those are checked themselves.
        if (([int]$rule.AceFlags -band [int][Security.AccessControl.AceFlags]::InheritOnly) -ne 0) { continue }
        if ("$($rule.AceType)" -like 'AccessDenied*') { continue }
        if (($rule.AccessMask -band $change) -ne 0 -and $trusted -notcontains $rule.SecurityIdentifier.Value) { "$($rule.SecurityIdentifier)" }
    }
}
function Get-AllChangers([string]$Path) {
    $found = @(Get-Changers (Get-Acl -LiteralPath $Path).Sddl $true)
    foreach ($name in $Files) { $found += @(Get-Changers (Get-Acl -LiteralPath (Join-Path $Path $name)).Sddl $false) }
    $found | Where-Object { $_ } | Sort-Object -Unique
}
# New files belong to whoever made them. Under Program Files they must belong to administrators.
function Set-Owner([string]$Path) {
    $administrators = [Security.Principal.SecurityIdentifier]::new('S-1-5-32-544')
    foreach ($one in @($Path) + @($Files | ForEach-Object { Join-Path $Path $_ })) {
        $acl = Get-Acl -LiteralPath $one
        if ($acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -ne $administrators.Value) { $acl.SetOwner($administrators); Set-Acl -LiteralPath $one -AclObject $acl }
    }
}

# If the last time was cut short: the old folder goes back, and a half-made one goes away.
function Repair([string]$Path) {
    foreach ($one in $Path, "$Path.old", "$Path.new") { Assert-Real $one }
    if (Test-There "$Path.old") {
        if (Test-There $Path) { if (-not (Remove-Ours "$Path.old")) { Stop-With 4 } } else { [IO.Directory]::Move("$Path.old", $Path) }
    }
    if (-not (Remove-Ours "$Path.new")) { Stop-With 4 }
}

function Add-Copy([string]$Path, [string]$Source, [string[]]$Expected, [bool]$Protected) {
    Assert-Real $Path
    Assert-Closed $Path
    Repair $Path
    if (@(Get-Others $Path).Count) { Stop-With 4 }
    $new = "$Path.new"; $old = "$Path.old"; $moved = $false
    try {
        [void][IO.Directory]::CreateDirectory($new)
        for ($i = 0; $i -lt $Files.Count; $i++) {
            Copy-One (Join-Path $Source $Files[$i]) (Join-Path $new $Files[$i])
            # The copy is checked, not the file it came from, which others could still change.
            if ((Get-Hash (Join-Path $new $Files[$i])) -ne $Expected[$i]) { Stop-With 5 }
        }
        if ($Protected) {
            Set-Owner $new
            if (@(Get-AllChangers $new).Count) { Stop-With 7 }
        }
        # Two renames. Before them the old copy is whole, and after them the new one.
        if (Test-There $Path) { [IO.Directory]::Move($Path, $old); $moved = $true }
        [IO.Directory]::Move($new, $Path)
    } catch {
        $code = Get-Code $_
        if ($moved -and -not (Test-There $Path)) { [IO.Directory]::Move($old, $Path) }
        try { [void](Remove-Ours $new) } catch { }
        if ($code) { Stop-With $code }
        Stop-With 6
    }
    # The new copy is in place. An old one that can't go now goes next time.
    try { [void](Remove-Ours $old) } catch { }
}

function Remove-Copy([string]$Path, [bool]$Protected) {
    foreach ($one in $Path, "$Path.old", "$Path.new") { Assert-Real $one; Assert-Closed $one }
    if ($Protected) {
        # Ends a counting session that a helper left behind, by our exact name. "Not found" is usual.
        $before = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
        & (Join-Path $System 'logman.exe') stop $Session -ets *> $null
        $ErrorActionPreference = $before
    }
    $gone = $true
    try { foreach ($one in $Path, "$Path.old", "$Path.new") { if (-not (Remove-Ours $one)) { $gone = $false } } } catch { if (Get-Code $_) { throw }; Stop-With 8 }
    if (-not $gone) { Stop-With 4 }
}

# The part that changes something. Returns an exit code.
function Invoke-Part([string]$What, [string]$Path, [string]$Source, [string[]]$Expected) {
    # Compared as Windows itself writes it, so that no detour leads there unnoticed.
    $real = [IO.Path]::GetFullPath($Path) -eq (Get-Folder)
    if (-not $real -and [IO.Path]::GetFullPath($Path).StartsWith([Environment]::GetFolderPath('ProgramFiles'), 'OrdinalIgnoreCase')) { return 3 }
    try {
        Assert-Real $Path
        if (Test-Installed $Path) { Stop-With 10 }
        if ($What -eq 'Add') { Add-Copy $Path $Source $Expected $real } else { Remove-Copy $Path $real }
        0
    } catch { $code = Get-Code $_; if ($code) { $code } elseif ($What -eq 'Add') { 6 } else { 8 } }
}

# Runs that part in a program of its own. It gets the hash of this script, so it runs exactly
# what the person started, even if somebody changes the file in the meantime.
function Get-Order([string]$Script, [string]$What, [string]$Path, [string]$Source, [string[]]$Expected) {
    $quote = { param($text) "'" + $text.Replace("'", "''") + "'" }
    $code = '$b=[IO.File]::ReadAllBytes(' + (& $quote $Script) + ');$h=[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($b)).Replace("-","");' +
        'if($h -ne "' + (Get-Hash $Script) + '"){exit 5};' +
        '& ([scriptblock]::Create([Text.Encoding]::UTF8.GetString($b))) -Part -Action ' + $What + ' -Target ' + (& $quote $Path) + ' -From ' + (& $quote $Source) + ' -Hashes ' + (& $quote ($Expected -join ','))
    '-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
}
function Invoke-Order([string]$Order, [bool]$AsAdministrator) {
    $how = @{ FilePath = (Join-Path $System 'WindowsPowerShell\v1.0\powershell.exe'); ArgumentList = $Order; Wait = $true; PassThru = $true; WindowStyle = 'Hidden' }
    if ($AsAdministrator) { $how.Verb = 'RunAs' }
    try { (Start-Process @how).ExitCode } catch { 9 }
}

function Read-Expected([string]$Source) {
    $listed = @{}
    foreach ($line in [IO.File]::ReadAllLines((Join-Path $Source 'sha256.txt'))) { if ($line -match '^([0-9A-Fa-f]{64}) [ *](\S+)$') { $listed[$Matches[2]] = $Matches[1].ToUpperInvariant() } }
    foreach ($name in $Files) { if (-not $listed[$name] -or (Get-Hash (Join-Path $Source $name)) -ne $listed[$name]) { Stop-With 5 }; $listed[$name] }
}

function Start-Work([string]$What, [string]$Path, [string]$Source, [string]$Script) {
    $real = -not $Path
    if ($real) { $Path = Get-Folder }
    $code = 0; $expected = @('')
    # Everything is looked at first, so that Windows does not ask for nothing.
    try {
        Assert-Real $Path
        if (Test-Installed $Path) { Stop-With 10 }
        if ($What -eq 'Add') { $expected = @(Read-Expected $Source); if (@(Get-Others $Path).Count) { Stop-With 4 } }
        elseif (-not (@($Path, "$Path.old", "$Path.new") | Where-Object { Test-There $_ })) { Write-Host 'There is no copy to remove.'; return 0 }
    } catch { $code = Get-Code $_; if (-not $code) { $code = 5 } }
    if (-not $code) {
        if ($real) {
            Write-Host "$(if ($What -eq 'Add') { 'This copies Alefwall and its emergency reset to' } else { 'This removes Alefwall and its emergency reset from' }) $Path"
            Write-Host 'Windows now asks for permission for "Windows PowerShell". Choose No to change nothing.'
        }
        $code = Invoke-Order (Get-Order $Script $What $Path $Source $expected) $real
    }
    Write-Host $(if ($Why.ContainsKey($code)) { $Why[$code] } else { "It stopped with code $code." })
    if ($code -eq 4) { foreach ($one in $Path, "$Path.old", "$Path.new") { foreach ($name in @(Get-Others $one)) { Write-Host "  not ours: $(Join-Path $one $name)" } } }
    if (-not $code -and $What -eq 'Add') {
        # Looked at again from here, without administrator rights.
        for ($i = 0; $i -lt $Files.Count; $i++) { if ((Get-Hash (Join-Path $Path $Files[$i])) -ne $expected[$i]) { Write-Host 'But a copied file differs.'; return 5 } }
        Write-Host 'All copies are the tested files.'
        $changers = @(Get-AllChangers $Path)
        Write-Host $(if ($changers.Count) { 'This is a practice folder: ordinary programs can change it.' } else { 'Only Windows and administrators can change them.' })
        if ($real -and $changers.Count) { return 7 }
    }
    $code
}

# History and settings, only if the person asks for it. No administrator rights are needed.
function Remove-Data([string]$Path) {
    if (-not (Test-There $Path)) { return $true }
    Assert-Real $Path
    foreach ($name in $DataFiles) {
        $file = Join-Path $Path $name
        if ((Test-There $file) -and -not (Test-Folder $file)) { [IO.File]::Delete($file) }
    }
    if ([IO.Directory]::GetFileSystemEntries($Path).Count -eq 0) { [IO.Directory]::Delete($Path, $false) }
    -not (Test-There $Path)
}

if ($Part) { exit (Invoke-Part $Action $Target $From $Hashes.Split(',')) }
if ($Action) {
    if (-not $From) { $From = Join-Path (Split-Path $PSScriptRoot) 'dist\for-program-files' }
    $code = Start-Work $Action $Target $From $PSCommandPath
    if (-not $code -and $Action -eq 'Remove' -and -not $Target) {
        Write-Host ''
        Write-Host 'Your history and settings are still there. Any other copy of Alefwall uses them too.'
        if ((Read-Host 'Delete them as well? This cannot be undone. Type yes to delete') -eq 'yes') {
            Write-Host $(if (Remove-Data (Join-Path $env:LOCALAPPDATA 'Alefwall')) { 'Deleted.' } else { 'Our files are deleted. Something else in that folder was kept.' })
        } else { Write-Host 'Kept.' }
    }
    exit $code
}
