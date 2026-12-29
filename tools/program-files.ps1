<# Puts Alefwall's programs and its emergency reset in one folder under Program Files, or takes them away.
The service that watches needs that, because a program that Windows runs by itself must not
lie where ordinary programs can swap it. See docs/program-files.md.

  Add-Alefwall.cmd, Remove-Alefwall.cmd   what a person starts
  -Target <folder>                        practice on an ordinary folder: Windows asks nothing

It ends no program but our own services and tray icon, asks our own window to close, and removes only our own files, by
name, from a real folder. #>
param(
    [ValidateSet('Add', 'Remove', '')][string]$Action = '',
    [string]$Target = '',
    [string]$From = '',
    # Set only by this script itself, for the part that runs as administrator.
    [string]$Hashes = '',
    [switch]$History,
    [switch]$Devices,
    [switch]$Part
)
$ErrorActionPreference = 'Stop'
# Only Windows' own tools and modules, never ones a person's own settings point to. No command
# may come before this, not even Join-Path: PowerShell would look for it in those places.
$System = [Environment]::GetFolderPath('System')
$env:PSModulePath = [IO.Path]::Combine($System, 'WindowsPowerShell\v1.0\Modules')
$Files = 'alefwall.exe', 'alefwall-counter.exe', 'alefwall-guard.exe', 'alefwall-recovery.exe', 'alefwall-service.exe', 'alefwall-tray.exe', 'Reset-Alefwall.cmd', 'sha256.txt'
$Service = 'alefwall-service.exe'; $Tray = 'alefwall-tray.exe'; $ServiceName = 'Alefwall'
$Guard = 'alefwall-guard.exe'; $GuardName = 'AlefwallGuard'
# The guard goes first, so that nothing is blocked any more while the rest is removed.
$Services = [ordered]@{ $Guard = $GuardName; $Service = $ServiceName }
$Sessions = 'Alefwall data counter', 'Alefwall watcher'
$DataFiles = 'history.txt', 'history.recent', 'history.days', 'history.hours', 'history.hours-new', 'history.ways', 'history.ways-new', 'history.places', 'history.places-new', 'history.new', 'history.recent-new', 'history.days-new', 'history.damaged', 'history.days-damaged', 'history.before', 'history.before-days', 'history.before-recent', 'history.before-new', 'makers.txt', 'makers.new', 'fine.txt', 'fine.new', 'groups.txt', 'groups.new', 'settings.txt', 'settings.new', 'settings-damaged.txt', 'window.txt', 'window.new', 'skips.txt', 'skips.new', 'log.txt', 'log-older.txt', 'opening', 'vpn'
# Why it stopped, as exit codes, because the administrator part has no window.
$Why = @{
    0 = 'Done.'
    2 = 'Alefwall is still open and did not close. Nothing was changed. Close its window and try again.'
    3 = 'The folder is a link to another place, so it was left alone.'
    4 = 'There are other files in the folder, so it was left alone.'
    5 = 'The programs are not the ones that were tested. Nothing was copied.'
    6 = 'Copying did not work. Everything is as it was before.'
    7 = 'Other people or programs could change the copied files, so they were taken away again.'
    8 = 'The removal is not finished. Try again.'
    9 = 'You said no, so nothing was changed.'
    10 = 'This copy came with the installer, so it was left alone. Remove or update it in Settings, Apps, Installed apps.'
    11 = 'The programs are in place, but not both services started. Alefwall works without them, but then it may watch only while it is open, or block nothing.'
    15 = 'Nothing was changed. This PC has a setting for .NET that Alefwall doesn''t know, so the part with administrator rights did not start. See below.'
    13 = 'Nothing was changed. The rules on this PC were made by a newer Alefwall. This older one can''t read them, so it would block nothing. Keep the newer one. To go back anyway, choose Forget all under Your rules in its Settings first, and turn the privacy shield off.'
    14 = 'Nothing was removed: the rules that Alefwall turned off in Windows Firewall could not be turned on again. Try again, or type no to that question.'
    12 = 'Another program has a service with the name Alefwall or AlefwallGuard, so it was left alone. Alefwall works without its own.'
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
function Assert-Closed([string]$Path, [string[]]$Names = $Files) {
    foreach ($name in $Names) {
        $file = Join-Path $Path $name
        if (-not (Test-There $file) -or (Test-Link $file) -or (Test-Folder $file)) { continue }
        # A program that just ended keeps its file for a moment longer.
        for ($i = 0; ; $i++) {
            $free = $true
            try { [IO.File]::Open($file, 'Open', 'ReadWrite', 'None').Dispose() }
            catch [UnauthorizedAccessException] { $free = ([IO.File]::GetAttributes($file) -band 1) -ne 0 }
            catch [IO.IOException] { $free = $false }
            if ($free) { break }
            if ($i -ge 15) { Stop-With 2 }
            Start-Sleep -Milliseconds 100
        }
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

# So that the reset is found by name in the Start menu, also without internet. It is no more than a way to
# the file, so nothing depends on it.
function Get-ResetLink { Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Reset Alefwall.lnk' }
function Get-LinkTarget([string]$Link) { (New-Object -ComObject WScript.Shell).CreateShortcut($Link).TargetPath }
function Add-ResetLink([string]$Link, [string]$Path) {
    try {
        if ((Test-There $Link) -and (Get-LinkTarget $Link) -ne (Join-Path $Path 'Reset-Alefwall.cmd')) { return }
        $new = (New-Object -ComObject WScript.Shell).CreateShortcut($Link)
        $new.TargetPath = Join-Path $Path 'Reset-Alefwall.cmd'; $new.WorkingDirectory = $Path
        $new.Description = 'Stops all blocking by Alefwall, if your internet does not work'; $new.IconLocation = (Join-Path $Path 'alefwall.exe') + ',0'
        $new.Save()
    } catch { }
}
# Only the one that leads to this copy.
function Remove-ResetLink([string]$Link, [string]$Path) {
    try { if ((Test-There $Link) -and (Get-LinkTarget $Link) -eq (Join-Path $Path 'Reset-Alefwall.cmd')) { [IO.File]::Delete($Link) } } catch { }
}

# One of our services, by its own program in that folder. It touches no other service.
function Invoke-Service([string]$Path, [string]$File, [string]$What) {
    $one = Start-Process (Join-Path $Path $File) -ArgumentList $What -PassThru -WindowStyle Hidden
    [void]$one.Handle
    if ($one.WaitForExit(90000)) { $one.ExitCode } else { $one.Kill(); 7 }
}
# Whether Windows has a service that runs our program from that folder.
function Test-Service([string]$Path, [string]$File) {
    $there = Get-CimInstance Win32_Service -Filter "Name='$($Services[$File])'" -ErrorAction SilentlyContinue
    [bool]($there -and "$($there.PathName)".Trim('"') -eq (Join-Path $Path $File))
}
# Its file is free only when the program has ended, a moment after Windows calls it stopped.
function Wait-Service([string]$Path, [string]$File) {
    for ($i = 0; $i -lt 50; $i++) { try { Assert-Closed $Path @($File); return } catch { Start-Sleep -Milliseconds 100 } }
}
# Stops and removes it before its file is replaced or deleted.
function Remove-Service([string]$Path, [string]$File, [bool]$Everything = $false) {
    if (Test-There (Join-Path $Path $File)) {
        $code = Invoke-Service $Path $File $(if ($Everything -and $File -eq $Service) { '--remove --with-history' } else { '--remove' })
        # 5: the service with our name is not ours, so there is none to remove.
        if ($code -and $code -ne 5) { Stop-With 8 }
        Wait-Service $Path $File
    } elseif (Test-Service $Path $File) {
        # Its program is gone, such as after a virus scanner took it.
        & (Join-Path $System 'sc.exe') stop $Services[$File] | Out-Null
        & (Join-Path $System 'sc.exe') delete $Services[$File] | Out-Null
        if ($LASTEXITCODE) { Stop-With 8 }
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

# The newest kind of rules that the guard beside this script can read. The same number is in crates/rules.
$RulesKind = 2
function Get-DevicesFile { [IO.Path]::Combine([Environment]::GetFolderPath('CommonApplicationData'), 'Alefwall', 'inward', 'turned-off.txt') }
function Get-RulesFile { [IO.Path]::Combine([Environment]::GetFolderPath('CommonApplicationData'), 'Alefwall', 'guard', 'rules.json') }
# 0 if there are no rules, or if they don't say.
function Get-RulesKind([string]$File) {
    try { if ([IO.File]::ReadAllText($File) -match '"alefwall_rules"\s*:\s*(\d{1,6})\b') { return [int]$Matches[1] } } catch { }
    0
}

function Add-Copy([string]$Path, [string]$Source, [string[]]$Expected, [bool]$Protected) {
    Assert-Real $Path
    Assert-Closed $Path ($Files | Where-Object { $_ -notin $Services.Keys })
    Repair $Path
    if (@(Get-Others $Path).Count) { Stop-With 4 }
    if ($Protected -and (Get-RulesKind (Get-RulesFile)) -gt $RulesKind) { Stop-With 13 }
    $new = "$Path.new"; $old = "$Path.old"; $moved = $false
    $had = @(if ($Protected) { $Services.Keys | Where-Object { Test-Service $Path $_ } })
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
        # Only now, so that it stops for as short as possible.
        foreach ($one in $had) { Remove-Service $Path $one }
        Assert-Closed $Path
        # Two renames. Before them the old copy is whole, and after them the new one.
        if (Test-There $Path) { [IO.Directory]::Move($Path, $old); $moved = $true }
        [IO.Directory]::Move($new, $Path)
    } catch {
        $code = Get-Code $_
        if ($moved -and -not (Test-There $Path)) { [IO.Directory]::Move($old, $Path) }
        try { [void](Remove-Ours $new) } catch { }
        foreach ($one in $had) { if ((Test-There (Join-Path $Path $one)) -and -not (Test-Service $Path $one)) { [void](Invoke-Service $Path $one '--install') } }
        if ($code) { Stop-With $code }
        Stop-With 6
    }
    # The new copy is in place. An old one that can't go now goes next time.
    try { [void](Remove-Ours $old) } catch { }
    if ($Protected) {
        Add-ResetLink (Get-ResetLink) $Path
        $codes = foreach ($one in $Service, $Guard) { Invoke-Service $Path $one '--install' }
        if ($codes | Where-Object { $_ }) { Stop-With $(if ($codes -contains 5) { 12 } else { 11 }) }
    }
}

function Remove-Copy([string]$Path, [bool]$Protected, [bool]$Everything = $false, [bool]$Again = $false) {
    foreach ($one in $Path, "$Path.old", "$Path.new") { Assert-Real $one; Assert-Closed $one ($Files | Where-Object { $_ -notin $Services.Keys }) }
    if ($Protected) {
        # First of all, because only our own program knows which rules it turned off. 12: there were none.
        if ($Again -and (Invoke-Service $Path $Guard '--allow-all-devices') -notin 0, 12) { Stop-With 14 }
        foreach ($one in $Services.Keys) { Remove-Service $Path $one $Everything }
        # Ends a counting session that was left behind, by our exact names. "Not found" is usual.
        $before = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
        foreach ($session in $Sessions) { & (Join-Path $System 'logman.exe') stop $session -ets *> $null }
        $ErrorActionPreference = $before
    }
    foreach ($one in $Path, "$Path.old", "$Path.new") { Assert-Closed $one }
    $gone = $true
    try { foreach ($one in $Path, "$Path.old", "$Path.new") { if (-not (Remove-Ours $one)) { $gone = $false } } } catch { if (Get-Code $_) { throw }; Stop-With 8 }
    if (-not $gone) { Stop-With 4 }
    if ($Protected) { Remove-ResetLink (Get-ResetLink) $Path }
}

# The part that changes something. Returns an exit code.
function Invoke-Part([string]$What, [string]$Path, [string]$Source, [string[]]$Expected, [bool]$Everything = $false, [bool]$Again = $false) {
    # Compared as Windows itself writes it, so that no detour leads there unnoticed.
    $real = [IO.Path]::GetFullPath($Path) -eq (Get-Folder)
    if (-not $real -and [IO.Path]::GetFullPath($Path).StartsWith([Environment]::GetFolderPath('ProgramFiles'), 'OrdinalIgnoreCase')) { return 3 }
    try {
        Assert-Real $Path
        if (Test-Installed $Path) { Stop-With 10 }
        if ($What -eq 'Add') { Add-Copy $Path $Source $Expected $real } else { Remove-Copy $Path $real $Everything $Again }
        0
    } catch { $code = Get-Code $_; if ($code) { $code } elseif ($What -eq 'Add') { 6 } else { 8 } }
}

# Runs that part in a program of its own. It gets the hash of this script, so it runs exactly
# what the person started, even if somebody changes the file in the meantime.
function Get-Order([string]$Script, [string]$What, [string]$Path, [string]$Source, [string[]]$Expected, [bool]$Everything = $false, [bool]$Again = $false) {
    # PowerShell ends a text at curly quotes too, so it says itself how to write them.
    $quote = { param($text) "'" + [Management.Automation.Language.CodeGeneration]::EscapeSingleQuotedStringContent($text) + "'" }
    $code = '$env:PSModulePath=[IO.Path]::Combine([Environment]::GetFolderPath("System"),"WindowsPowerShell\v1.0\Modules");$b=[IO.File]::ReadAllBytes(' + (& $quote $Script) + ');$h=[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($b)).Replace("-","");' +
        'if($h -ne "' + (Get-Hash $Script) + '"){exit 5};' +
        '& ([scriptblock]::Create([Text.Encoding]::UTF8.GetString($b))) -Part -Action ' + $What + ' -Target ' + (& $quote $Path) + ' -From ' + (& $quote $Source) + ' -Hashes ' + (& $quote ($Expected -join ',')) + $(if ($Everything) { ' -History' }) + $(if ($Again) { ' -Devices' })
    '-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
}
# Through cmd.exe, which leaves out a person's settings for .NET before PowerShell starts. Always
# with /d and with no command inside "for /f".
$NetSettings = 'COR_ENABLE_PROFILING', 'COR_PROFILER', 'COR_PROFILER_PATH', 'COR_PROFILER_PATH_32', 'COR_PROFILER_PATH_64', 'COMPLUS_Version', 'COMPLUS_InstallRoot', 'COMPLUS_DefaultVersion', 'COMPLUS_BuildFlavor', 'COMPLUS_ShimHookLibrary', 'COMPLUS_JitName', 'COMPLUS_AltJit', 'COMPLUS_AltJitName', 'APPDOMAIN_MANAGER_ASM', 'APPDOMAIN_MANAGER_TYPE'
# If any other is left after that, PowerShell doesn't start at all: 15.
$NetStarts = 'COR_', 'COMPLUS_', 'APPDOMAIN_MANAGER_'
function Invoke-Order([string]$Order, [bool]$AsAdministrator) {
    $cmd = Join-Path $System 'cmd.exe'; $windows = Split-Path $System
    $clear = "set `"ComSpec=$cmd`" & set `"SystemRoot=$windows`" & set `"windir=$windows`" & " + (($NetSettings | ForEach-Object { "set `"$_=`"" }) -join ' & ') + ' & ' + (($NetStarts | ForEach-Object { "(set $_) >nul 2>&1 && exit 15" }) -join ' & ')
    $order = "/e:on /v:off /d /s /c `"$clear & `"$(Join-Path $System 'WindowsPowerShell\v1.0\powershell.exe')`" $Order`""
    # Windows would cut a longer one.
    if ($order.Length -gt 8000) { return 6 }
    $how = @{ FilePath = $cmd; ArgumentList = $order; Wait = $true; PassThru = $true; WindowStyle = 'Hidden' }
    if ($AsAdministrator) { $how.Verb = 'RunAs' }
    try { (Start-Process @how).ExitCode } catch { 9 }
}

function Read-Expected([string]$Source) {
    # The list is copied too, for our programs to know each other by. Read once, so that what
    # is checked here is what gets copied.
    $listed = @{}; $list = [IO.File]::ReadAllBytes((Join-Path $Source 'sha256.txt'))
    foreach ($line in [Text.Encoding]::ASCII.GetString($list).TrimEnd() -split "`r?`n") {
        if ($line -notmatch '^([0-9A-Fa-f]{64}) [ *](\S+)$' -or $listed[$Matches[2]] -or $Files -notcontains $Matches[2]) { Stop-With 5 }
        $listed[$Matches[2]] = $Matches[1].ToUpperInvariant()
    }
    $listed['sha256.txt'] = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($list)).Replace('-', '')
    foreach ($name in $Files) { if (-not $listed[$name] -or (Get-Hash (Join-Path $Source $name)) -ne $listed[$name]) { Stop-With 5 }; $listed[$name] }
}

# The icon near the clock runs as the person, so it is closed and shown from here.
function Test-Tray([string]$Path) {
    $file = Join-Path $Path $Tray
    @(Get-Process ([IO.Path]::GetFileNameWithoutExtension($Tray)) -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $file }).Count -gt 0
}
function Close-Tray([string]$Path) {
    Start-Process (Join-Path $Path $Tray) -ArgumentList '--quit' -Wait
    for ($i = 0; $i -lt 30 -and (Test-Tray $Path); $i++) { Start-Sleep -Milliseconds 100 }
}
# Alefwall's own window closes as if its X was pressed, so it saves everything first. Returns
# whether nothing of ours is open there, so that Windows doesn't ask for something that can't work.
function Close-Window([string]$Path) {
    $open = {
        foreach ($name in $Files | Where-Object { $_ -like '*.exe' -and $_ -notin $Service, $Guard, $Tray }) {
            Get-Process ([IO.Path]::GetFileNameWithoutExtension($name)) -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq (Join-Path $Path $name) }
        }
    }
    if (& $open | Where-Object { $_.Name -eq 'alefwall' }) { [void](Start-Process (Join-Path $Path 'alefwall.exe') -ArgumentList '--close' -PassThru -WindowStyle Hidden).WaitForExit(5000) }
    for ($i = 0; $i -lt 50 -and @(& $open).Count; $i++) { Start-Sleep -Milliseconds 100 }
    -not @(& $open).Count
}
# It no longer starts with Windows, if that was the one from this folder.
function Remove-Start([string]$Path, [string]$Under = 'Software\Microsoft\Windows\CurrentVersion') {
    $run = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("$Under\Run", $true)
    if (-not $run) { return }
    try {
        $runs = "$($run.GetValue('Alefwall'))".Trim('"')
        if ($runs -and $runs -ne (Join-Path $Path $Tray)) { return }
        $run.DeleteValue('Alefwall', $false)
    } finally { $run.Dispose() }
    # Windows notes here that it was turned off in its own settings, and would keep that.
    $note = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("$Under\Explorer\StartupApproved\Run", $true)
    if ($note) { try { $note.DeleteValue('Alefwall', $false) } finally { $note.Dispose() } }
}

# Everything of ours that Windows or this person can have, by name. Only looks.
function Get-Traces([hashtable]$Look) {
    foreach ($name in $Look.Service) { if (Get-Service $name -ErrorAction SilentlyContinue) { 'service' } }
    if (Test-There $Look.Folder) { 'program folder' }
    if ((Test-There "$($Look.Folder).new") -or (Test-There "$($Look.Folder).old")) { 'half-made program folder' }
    if (Test-There $Look.Histories) { 'histories in ProgramData' }
    if (Test-There $Look.Settings) { 'settings in LocalAppData' }
    foreach ($place in 'Run', 'Explorer\StartupApproved\Run') {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("$($Look.Start)\$place")
        if ($key) { try { if ($null -ne $key.GetValue('Alefwall')) { "start entry in $place" } } finally { $key.Dispose() } }
    }
    foreach ($session in $Look.Sessions) { & (Join-Path $System 'logman.exe') query $session -ets *> $null; if (-not $LASTEXITCODE) { "event session $session" } }
    foreach ($name in $Look.Service) { if (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\EventLog\Application\$name") { 'event log source' } }
    foreach ($menu in $Look.Shortcuts) { if (Test-There $menu) { "shortcuts in $menu" } }
    foreach ($program in $Look.Programs) { if (Get-Process -Name $program -ErrorAction SilentlyContinue | Where-Object { "$($_.Path)" -like "$($Look.Folder)\*" }) { "$program is running" } }
    foreach ($name in $Look.Pipe) { if ([IO.Directory]::GetFiles('\\.\pipe\') -contains "\\.\pipe\$name") { 'pipe' } }
}

# Apps that Alefwall put on the VPN's list would stay there, so the person is asked first. The
# window's own program knows them and the VPN's tool. It runs as the person, and can't add any.
function Read-Skips([string]$Path, [string]$What, [string]$File = 'alefwall.exe') {
    $start = [Diagnostics.ProcessStartInfo]::new((Join-Path $Path $File), $What)
    $start.UseShellExecute = $false; $start.RedirectStandardOutput = $true; $start.StandardOutputEncoding = [Text.Encoding]::UTF8; $start.CreateNoWindow = $true
    $run = [Diagnostics.Process]::Start($start); $text = $run.StandardOutput.ReadToEnd(); $run.WaitForExit()
    # 12: there are none.
    if ($run.ExitCode -notin 0, 12) { throw 'no answer' }
    @($text -split "`n" | Where-Object { $_ })
}
function Test-Administrator { [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) }
function Undo-Skips([string]$Path, [string]$Data) {
    # Older versions have no such file, and don't know the question.
    $file = Join-Path $Data 'skips.txt'
    if (-not (Test-There $file) -or -not (Test-There (Join-Path $Path 'alefwall.exe'))) { return }
    $show = { param($Apps) foreach ($app in $Apps) { Write-Host "  $app" } }
    $stay = 'They stay on your VPN''s list and keep skipping it. To change that, open your VPN app and look for "Split tunneling".'
    try { $apps = @(Read-Skips $Path '--skips') } catch { Write-Host "Alefwall couldn't check which apps it let skip the VPN. $stay"; return }
    if (-not $apps.Count) { return }
    Write-Host 'Alefwall let these apps skip your VPN:'; & $show $apps
    if (Test-Administrator) { Write-Host "$stay This window runs as administrator, so Alefwall doesn't touch them from here."; return }
    if ((Read-Host 'Press Enter to let them use the VPN again, or type no to leave them') -eq 'no') { Write-Host $stay; return }
    try { $left = @(Read-Skips $Path '--use-vpn') } catch { $left = $apps }
    if ($left.Count) { Write-Host 'Your VPN did not take these off its list:'; & $show $left; Write-Host $stay } else { Write-Host 'Done. They use the VPN again after you restart them.' }
}

# Rules of Windows Firewall that Alefwall turned off stay off without it, so the person is asked.
# Returns whether they go on again, which only an administrator can do.
function Read-Devices([string]$Path) {
    if (-not (Test-There (Get-DevicesFile)) -or -not (Test-There (Join-Path $Path $Guard))) { return $false }
    $stay = 'Other devices still can''t connect to them. To change that, turn their rules on in Windows Firewall.'
    try { $apps = @(Read-Skips $Path '--stopped-devices' $Guard) } catch { Write-Host 'Alefwall couldn''t check which apps it stopped other devices connecting to. To look yourself, open Windows Firewall.'; return $false }
    if (-not $apps.Count) { return $false }
    Write-Host 'You stopped other devices connecting to these apps:'; foreach ($app in $apps) { Write-Host "  $app" }
    if ((Read-Host 'Press Enter to allow it again, or type no to leave it') -eq 'no') { Write-Host $stay; return $false }
    $true
}

function Start-Work([string]$What, [string]$Path, [string]$Source, [string]$Script, [bool]$Everything = $false) {
    $real = -not $Path
    if ($real) { $Path = Get-Folder }
    $code = 0; $expected = @(''); $again = $false
    # Everything is looked at first, so that Windows does not ask for nothing.
    try {
        Assert-Real $Path
        if (Test-Installed $Path) { Stop-With 10 }
        if ($What -eq 'Add') { $expected = @(Read-Expected $Source); if (@(Get-Others $Path).Count) { Stop-With 4 } }
        elseif (-not (@($Path, "$Path.old", "$Path.new") | Where-Object { Test-There $_ })) { Write-Host 'There is no copy to remove.'; return 0 }
        if (-not (Close-Window $Path)) { Stop-With 2 }
    } catch { $code = Get-Code $_; if (-not $code) { $code = 5 } }
    if (-not $code) {
        if ($real) {
            if ($What -eq 'Add') {
                Write-Host "This copies Alefwall and its emergency reset to $Path"
                Write-Host 'It also adds two services that start with Windows. One watches connections, the other blocks the apps you choose, and nothing until you turn it on. If you kept your settings and blocking was on, it blocks those apps again.'
            } else { Undo-Skips $Path (Join-Path $env:LOCALAPPDATA 'Alefwall'); $again = Read-Devices $Path; Write-Host "This removes Alefwall, its services and its emergency reset from $Path" }
            Write-Host 'Windows now asks for permission for "Windows Command Processor". Choose No to change nothing.'
        }
        $first = -not (Test-There (Join-Path $Path $Tray)); $shown = $real -and (Test-Tray $Path)
        if ($shown) { Close-Tray $Path }
        $code = Invoke-Order (Get-Order $Script $What $Path $Source $expected $Everything $again) $real
        if ($real -and $What -eq 'Remove' -and -not $code) { Remove-Start $Path }
        # The first time it is also set to start with Windows. Its menu can turn that off.
        elseif ($real -and (Test-There (Join-Path $Path $Tray))) {
            if ($first) { Start-Process (Join-Path $Path $Tray) -ArgumentList '--first-time' -WorkingDirectory $Path } elseif ($shown) { Start-Process (Join-Path $Path $Tray) -WorkingDirectory $Path }
        }
    }
    Write-Host $(if ($Why.ContainsKey($code)) { $Why[$code] } else { "It stopped with code $code." })
    if ($code -eq 15) {
        $all = foreach ($where in 'Process', 'User', 'Machine') { [Environment]::GetEnvironmentVariables($where).Keys }
        $left = @($all | Where-Object { $name = $_; $NetSettings -notcontains $name -and @($NetStarts | Where-Object { $name -like ($_.Replace('_', '[_]') + '*') }).Count } | Sort-Object -Unique)
        foreach ($name in $left) { Write-Host "  $name" }
        Write-Host 'Tools for developers sometimes leave one. In the Start menu, search for "environment variables", remove it there, sign out and in, and try again. If you don''t know it, ask someone who looks after this PC.'
    }
    if ($code -eq 4) { foreach ($one in $Path, "$Path.old", "$Path.new") { foreach ($name in @(Get-Others $one)) { Write-Host "  not ours: $(Join-Path $one $name)" } } }
    if ($code -in 0, 11, 12 -and $What -eq 'Add') {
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

if ($Part) { exit (Invoke-Part $Action $Target $From $Hashes.Split(',') $History $Devices) }
if ($Action) {
    if (-not $From) { $From = Join-Path (Split-Path $PSScriptRoot) 'dist\for-program-files' }
    $all = $false
    if ($Action -eq 'Remove' -and -not $Target) {
        Write-Host 'Alefwall keeps its history, settings and blocked apps unless you say otherwise.'
        Write-Host 'The history is of everybody who used Alefwall on this PC.'
        $all = (Read-Host 'Delete history, settings and blocked apps as well? This cannot be undone. Type yes to delete, or press Enter to keep them') -eq 'yes'
        Write-Host ''
    }
    $code = Start-Work $Action $Target $From $PSCommandPath $all
    if ($all -and -not $code) {
        Write-Host $(if (Remove-Data (Join-Path $env:LOCALAPPDATA 'Alefwall')) { 'History and settings are deleted.' } else { 'Our files are deleted. Something else in that folder was kept.' })
    }
    exit $code
}
