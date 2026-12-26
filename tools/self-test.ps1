<# Tries simple tricks against Alefwall and says PASS, FAIL or NOT TESTED for each. Run it by
hand after build.cmd:

  powershell -ExecutionPolicy Bypass -File tools\self-test.ps1

It uses only our own files, copies in a temporary folder and our own test programs. It asks for
no permission, opens no window and changes no setting. PASS means that this one trick did not
work, not that nothing else could. #>
param([string]$Programs = '')
$ErrorActionPreference = 'Stop'
$top = Split-Path $PSScriptRoot
if (-not $Programs) { $Programs = Join-Path $top 'dist\for-program-files' }
$system = [Environment]::GetFolderPath('System')
$shell = "$system\WindowsPowerShell\v1.0\powershell.exe"
$safe = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Alefwall'
$root = Join-Path ([IO.Path]::GetTempPath()) "alefwall-self-test-$PID"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$count = @{ 'PASS' = 0; 'FAIL' = 0; 'NOT TESTED' = 0 }
function Say([string]$Result, [string]$What) { $count[$Result]++; '{0,-10}  {1}' -f $Result, $What }
function Try-It([string]$What, [scriptblock]$Test) {
    try { $good = & $Test } catch { $good = "$($_.Exception.Message)" }
    if ($good -is [bool] -and $good) { Say 'PASS' $What } else { Say 'FAIL' "$What ($good)" }
}
# Starts a program without a window and gives back its exit code and text. Ended after 60 seconds.
function Start-One([string]$File, [string]$Arguments, [string]$Text = '') {
    $how = [Diagnostics.ProcessStartInfo]::new($File, $Arguments)
    $how.UseShellExecute = $false; $how.CreateNoWindow = $true
    $how.RedirectStandardInput = $true; $how.RedirectStandardOutput = $true; $how.RedirectStandardError = $true
    $one = [Diagnostics.Process]::Start($how)
    $out = $one.StandardOutput.ReadToEndAsync(); $problems = $one.StandardError.ReadToEndAsync()
    try { $one.StandardInput.Write($Text); $one.StandardInput.Close() } catch { }
    if (-not $one.WaitForExit(60000)) { $one.Kill(); $one.WaitForExit(); throw 'it took too long' }
    [pscustomobject]@{ Code = $one.ExitCode; Text = $out.Result.Trim(); Problems = $problems.Result }
}
# What Alefwall's own file reader says about a file: kind, publisher, name, tool.
function Read-One([string]$Path) { , (Start-One "$Programs\alefwall.exe" '--read-files' "$Path`n").Text.Split("`t") }
# One of our tests by its exact name. A test that no longer exists is no PASS.
function Test-Rust([string]$Package, [string]$Name, [string]$More = '') {
    # Cargo reports its progress as if it were errors.
    $ErrorActionPreference = 'Continue'
    $all = & cargo test --release --offline -p $Package @($More.Split(' ', [StringSplitOptions]::RemoveEmptyEntries)) $Name 2>$null
    if ($all -match "^test (\S+::)?$Name \.\.\. ok$") { $true } else { 'the test did not pass' }
}
# The reset's own check of a protected copy, taken from the file itself.
function Test-Rights([string]$Folder, [bool]$AsIs) {
    $lines = [IO.File]::ReadAllLines("$top\Reset-Alefwall.cmd") | Where-Object { $_ -match '^set "CHECK=(.*)"$' } | ForEach-Object { $_.Substring(11, $_.Length - 12).Replace('%CHECK%', '') }
    $code = -join $lines
    if (-not $AsIs) {
        $place = "[IO.Path]::Combine([Environment]::GetFolderPath('ProgramFiles'), 'Alefwall')"
        if (-not $code.Contains($place)) { throw 'the check in the reset file has changed' }
        $code = $code.Replace($place, '$env:SAFE')
    }
    $env:SAFE = $Folder
    try { (Start-One $shell ('-NoProfile -NonInteractive -EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))).Code -eq 0 } finally { $env:SAFE = $null }
}

$ready = Test-Path "$Programs\alefwall.exe"
$rust = [bool](Get-Command cargo -ErrorAction SilentlyContinue)
# A broken library would otherwise make Windows show a message.
Add-Type -Namespace SelfTest -Name Quiet -MemberDefinition '[DllImport("kernel32.dll")] public static extern uint SetErrorMode(uint mode);'
[void][SelfTest.Quiet]::SetErrorMode(0x8007)
Push-Location $top
try {
    [void][IO.Directory]::CreateDirectory($root)
    'Names and folders'
    if ($ready) {
        Copy-Item "$system\cmd.exe" "$root\holiday photos.exe"
        Try-It 'a Windows tool under another name is still known' { $said = Read-One "$root\holiday photos.exe"; $said[0] -eq 'valid' -and $said[3] -eq 'tool' }
        [void][IO.Directory]::CreateDirectory("$root\Google\Chrome\Application")
        Copy-Item "$Programs\alefwall-recovery.exe" "$root\Google\Chrome\Application\chrome.exe"
        Try-It 'a fake chrome.exe in a folder like the real one has no valid signature' { (Read-One "$root\Google\Chrome\Application\chrome.exe")[0] -ne 'valid' }
        # One changed byte in a signed file.
        $bytes = [IO.File]::ReadAllBytes("$system\cmd.exe"); $bytes[$bytes.Length / 2] = $bytes[$bytes.Length / 2] -bxor 1
        [IO.File]::WriteAllBytes("$root\cmd.exe", $bytes)
        Try-It 'a changed Windows tool has no valid signature' { (Read-One "$root\cmd.exe")[0] -ne 'valid' }
    } else { Say 'NOT TESTED' 'fake names and changed files: run build.cmd first' }
    if ($rust) {
        Try-It 'a tool that attackers misuse is never hidden, by its file and by its name' { Test-Rust 'alefwall-core' 'found_by_the_signed_file_and_by_name' }
        Try-It 'a folder named like a game proves nothing' { Test-Rust 'alefwall' 'a_folder_named_like_a_game_proves_nothing' }
    } else { Say 'NOT TESTED' 'the list of apps: Rust is missing' }

    ''; 'Emergency reset'
    if ($ready) {
        foreach ($name in 'alefwall', 'alefwall-recovery', 'alefwall-counter', 'alefwall-service', 'alefwall-tray') { Copy-Item "$Programs\$name.exe" $root }
        foreach ($library in 'fwpuclnt', 'version', 'wintrust', 'crypt32', 'iphlpapi', 'dwmapi', 'uxtheme', 'dwrite', 'uiautomationcore', 'comctl32', 'bcryptprimitives') { [IO.File]::WriteAllText("$root\$library.dll", 'not a library') }
        # Loading one of the planted files would keep the program from starting.
        Try-It 'the reset ignores libraries planted beside it' { (Start-One "$root\alefwall-recovery.exe" '--help').Code -eq 2 }
        Try-It 'the window program ignores them too' { (Start-One "$root\alefwall.exe" '--read-files' "$system\notepad.exe`n").Text.StartsWith('valid') }
        # Outside its folder the service refuses to be added, and the icon has none to close.
        Try-It 'and so do the service and the tray icon' { (Start-One "$root\alefwall-service.exe" '--install').Code -eq 3 -and (Start-One "$root\alefwall-tray.exe" '--quit').Code -eq 0 }
        Try-It 'and so does the counting helper' { $code = (Start-One "$root\alefwall-counter.exe" '').Code; $code -ge 0 -and $code -lt 256 }
        [void][IO.Directory]::CreateDirectory("$root\from")
        Copy-Item "$Programs\*" "$root\from"
        [IO.File]::AppendAllText("$root\from\Reset-Alefwall.cmd", "`r`nrem swapped")
        Try-It 'a swapped reset file is not copied to the protected folder' {
            & $shell -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\program-files.ps1" -Action Add -Target "$root\practice" -From "$root\from" | Out-Null
            $LASTEXITCODE -eq 5 -and -not (Test-Path "$root\practice")
        }
        Copy-Item "$top\Reset-Alefwall.cmd" $root
        Try-It 'the reset does not trust a copy that ordinary programs can change' { -not (Test-Rights $root $false) }
    } else { Say 'NOT TESTED' 'planted libraries and swapped files: run build.cmd first' }
    if ($rust) { Try-It 'the reset still works without a protected copy' { Test-Rust 'alefwall-recovery' 'without_a_working_protected_copy_it_goes_on_as_before' '--test reset' } }
    else { Say 'NOT TESTED' 'the reset without a protected copy: Rust is missing' }
    if (Test-Path "$safe\Reset-Alefwall.cmd") {
        Try-It 'the protected copy is trusted' { Test-Rights $safe $true }
        Try-It 'and this person cannot change it' { try { [IO.File]::Open("$safe\Reset-Alefwall.cmd", 'Open', 'Write', 'ReadWrite').Dispose(); $false } catch { $_.Exception.InnerException -is [UnauthorizedAccessException] } }
    } else { Say 'NOT TESTED' 'the protected copy: there is no reset file under Program Files' }
    Say 'NOT TESTED' 'the question from Windows: this script never asks for permission'

    ''; 'Connections and counting'
    if ($rust) {
        Try-It 'IPv4 and IPv6 connections are both seen' { Test-Rust 'alefwall-watch' 'both_kinds_of_connections_are_seen' }
        Try-It 'a stranger on the counting pipe is turned away' { Test-Rust 'alefwall-counter' 'a_stranger_on_the_pipe_is_turned_away' '--features trial --target-dir target/counter-trial' }
        Try-It 'the counting helper serves only the window that started it' { Test-Rust 'alefwall-counter' 'the_helper_serves_only_the_window_that_started_it' '--features trial --target-dir target/counter-trial' }
    } else { Say 'NOT TESTED' 'connections and the counting pipe: Rust is missing' }

    ''; 'The service, in a practice folder'
    if ($rust) {
        $trial = '--features trial --target-dir target/counter-trial'
        Try-It 'a fake service is recognised' { Test-Rust 'alefwall-service' 'a_fake_service_is_recognised' $trial }
        Try-It 'a fake window or another stranger gets no answer' { Test-Rust 'alefwall-service' 'a_stranger_gets_no_answer' $trial }
        Try-It 'damaged and oversized messages end only that talk' { Test-Rust 'alefwall-service' 'damaged_and_oversized_messages_end_only_that_talk' $trial }
        Try-It 'asking too often ends the talk' { Test-Rust 'alefwall-service' 'asking_too_often_or_with_too_many_ends_it' $trial }
        Try-It 'a changed history file does no harm' { Test-Rust 'alefwall-service' 'a_changed_history_does_no_harm' $trial }
        Try-It 'nobody sees what other people do' { Test-Rust 'alefwall-service' 'nobody_sees_what_others_do' $trial }
        Try-It 'a killed service comes back with its history' { Test-Rust 'alefwall-service' 'a_killed_service_comes_back_with_its_history' $trial }
        Try-It 'nothing in it can block or filter' { Test-Rust 'alefwall-service' 'the_program_has_nothing_to_filter_with' }
    } else { Say 'NOT TESTED' 'the service: Rust is missing' }
    if ((Get-CimInstance Win32_Service -Filter "Name='Alefwall'" -ErrorAction SilentlyContinue)) {
        Try-It 'the installed service runs without administrator rights' { (Get-CimInstance Win32_Service -Filter "Name='Alefwall'").StartName -eq 'NT AUTHORITY\LocalService' }
        Try-It 'and this person cannot stop it' { (Start-One "$system\sc.exe" 'stop Alefwall').Code -eq 5 }
        Try-It 'or add files to its folder' { try { [IO.File]::WriteAllText("$env:ProgramData\Alefwall\x.txt", 'x'); [IO.File]::Delete("$env:ProgramData\Alefwall\x.txt"); $false } catch { $true } }
    } else { Say 'NOT TESTED' 'the installed service: there is none' }
} finally {
    Pop-Location
    if (Test-Path $root) { [IO.Directory]::Delete($root, $true) }
}
''
"$($count['PASS']) PASS, $($count['FAIL']) FAIL, $($count['NOT TESTED']) NOT TESTED"
exit [int]($count['FAIL'] -gt 0)
