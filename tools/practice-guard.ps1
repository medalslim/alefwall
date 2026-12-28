<# The window's own code and the guard together, in a practice folder: an engine that filters
nothing, no administrator rights, no window. Needs the trial builds of both. The pictures go to
target\guard-shots. With -Standard the guard treats the window as one of an account that is no
administrator's, so each change goes through Windows' question. With -Net it tries what happens if
nobody confirms that everything still works, which takes three minutes. #>
param([string]$Width = '1200', [string]$Height = '760', [string]$Scale = '1', [switch]$Standard, [switch]$Net)
$ErrorActionPreference = 'Stop'
$top = Split-Path $PSScriptRoot
$folder = "$top\target\practice-guard-$PID"; $mine = "$top\target\guard-shots\$Width"; $pipe = "alefwall-window-guard-$PID"
$bad = 0
function Check([string]$What, $Got, $Want) { if ("$Got" -ceq "$Want") { "ok    $What" } else { $script:bad++; "WRONG ${What}: got '$Got', want '$Want'" } }
function Start-Guard { $script:guard = [Diagnostics.Process]::Start($how); Start-Sleep -Milliseconds 400 }
function Start-Window([string]$Kind) {
    $env:ALEFWALL_TRIAL_NET = $Kind
    Remove-Item "$mine\turned-on.txt", "$mine\guard.txt" -ErrorAction SilentlyContinue
    Start-Process "$folder\alefwall.exe" -PassThru -WindowStyle Hidden
}
# The window that is ended by force as soon as blocking is on.
function Stop-Midway {
    $it = Start-Window 'crash'
    for ($i = 0; $i -lt 200 -and -not (Test-Path "$mine\turned-on.txt"); $i++) { Start-Sleep -Milliseconds 100 }
    $said = [IO.File]::ReadAllText("$mine\turned-on.txt"); $it.Kill(); $it.WaitForExit(); $said
}
function Look-Again { $it = Start-Window 'look'; [void]$it.WaitForExit(20000); [IO.File]::ReadAllText("$mine\guard.txt") }
$guard = $null
try {
    [void][IO.Directory]::CreateDirectory($folder); [void][IO.Directory]::CreateDirectory($mine)
    Get-ChildItem $mine -File | Remove-Item
    Copy-Item "$top\target\counter-trial\release\alefwall-guard.exe", "$top\target\trial\release\alefwall.exe" $folder
    $lines = foreach ($name in 'alefwall-guard.exe', 'alefwall.exe') { "$((Get-FileHash "$folder\$name").Hash.ToLower()) *$name" }
    [IO.File]::WriteAllLines("$folder\sha256.txt", [string[]]$lines)
    # Made-up rules of Windows Firewall: two for one app alone, one that is off, and one for another.
    $app = 'App=c:\users\example\appdata\local\temp\setup_helper.exe'; $head = 'v2.33|Active=TRUE|Dir=In|Action=Allow'
    $rules = "a`t$head|Protocol=6|$app|Name=setup_helper|", "b`t$head|Protocol=17|$app|Name=setup_helper|", "c`t$($head.Replace('TRUE', 'FALSE'))|LPort=9|$app|Name=Off before|", "d`t$head|Protocol=6|LPort=57621|Name=Music|"
    [IO.File]::WriteAllLines("$folder\firewall.txt", [string[]]$rules)
    $how = [Diagnostics.ProcessStartInfo]::new("$folder\alefwall-guard.exe", "--practice `"$folder`" $pipe")
    if ($Standard) { $how.EnvironmentVariables['ALEFWALL_TRIAL_STANDARD'] = '1' }
    $how.UseShellExecute = $false; $how.CreateNoWindow = $true; $how.RedirectStandardInput = $true
    Start-Guard
    $env:ALEFWALL_TRIAL = 'guard'; $env:ALEFWALL_TRIAL_LIVE = 'counting'; $env:ALEFWALL_TRIAL_DIR = $mine; $env:ALEFWALL_TRIAL_GUARD = "$folder|$pipe"
    $env:ALEFWALL_TRIAL_WIDTHS = $Width; $env:ALEFWALL_TRIAL_HEIGHT = $Height; $env:ALEFWALL_TRIAL_SCALE = $Scale
    if ($Net) {
        $off = 'before status: Blocking was turned off because nobody confirmed it \| Nothing is blocked'
        $first = Stop-Midway
        Check 'the window asks whether everything still works' ($first -match 'turned on question: true[\s\S]*turned on: Alefwall is on') $true
        Check 'on the disk it is still off' ([IO.File]::ReadAllText((Get-ChildItem $folder -Recurse -Filter rules.json).FullName) -match '"mode"\s*:\s*"off"') $true
        Start-Sleep -Seconds 40
        Check 'with the window gone, the time goes on' ((Look-Again) -match 'before: Alefwall is on') $true
        Start-Sleep -Seconds 20
        Check 'and after a minute it is off, and says why' ((Look-Again) -match $off) $true
        $it = Start-Window 'stay'; [void]$it.WaitForExit(80000); $last = [IO.File]::ReadAllText("$mine\guard.txt")
        Check 'turned on again, and nobody at the open window' ($last -match 'turned on question: true[\s\S]*turned on: Alefwall is on') $true
        Check 'it is off after a minute too, and the question is gone' "$($last -match 'nobody question: false') $($last -match $off.Replace('before', 'nobody'))" 'True True'
        $env:ALEFWALL_TRIAL_TWO = '1'; [void](Look-Again)
        Check 'two VPNs are said only when nothing is wrong with Alefwall itself' ([IO.File]::ReadAllText("$mine\guard.txt") -match $off) $true
        [void](Stop-Midway)
        Check 'and then the top line names them' ([IO.File]::ReadAllText("$mine\turned-on.txt") -match 'turned on status: Two VPNs are on and may block each other \| Some apps may not get online\.') $true
        $env:ALEFWALL_TRIAL_TWO = $null; $guard.Kill(); $guard.WaitForExit(); Start-Guard
        Check 'the guard ended by force meanwhile: off after its start' ((Look-Again) -match $off) $true
    } else {
    $one = Start-Process "$folder\alefwall.exe" -PassThru -WindowStyle Hidden
    if (-not $one.WaitForExit(120000)) { $one.Kill(); throw 'the window code took too long' }
    $said = @{}; foreach ($line in [IO.File]::ReadAllLines("$mine\guard.txt")) { $name, $rest = $line -split ': ', 2; $said[$name] = $rest; "      $line" }
    Check 'it starts off, and nothing is blocked' $said['off'] 'Alefwall is off | Nothing is blocked | Turn on |  |  |  | '
    Check 'an app chosen while off is not called blocked' ($said['chosen'] -match '^Alefwall is off \| Nothing is blocked .* Chrome will be blocked when you turn blocking on .*\?$') $true
    Check 'blocking while off asks one question' ($said['asked question'] -match '^true \| Google Chrome \| Google Chrome can still go online until blocking is on\.') $true
    Check 'Escape changes nothing, and the keyboard is back on that row' "$($said['closed question'] -match '^false .*\| Google Chrome \|') $($said['closed'] -match '\| $')" 'True True'
    Check 'the menu on My data asks the same question' ($said['asked on My data question'] -match '^true \| Google Chrome \| Google Chrome can still go online until blocking is on\.') $true
    Check 'and Escape goes back to its row there' ($said['closed on My data question'] -match '^false .*\| Google Chrome \|') $true
    Check 'no row changes its place under the pointer, also on a switch' ([IO.File]::ReadAllText("$mine\held.txt")) 'true'
    Check 'the top says that nothing is blocked yet' ($said['chosen status'] -match '^1 app is marked, but blocking is off \| Google Chrome can still go online\.') $true
    Check 'with a button that turns it on, and plain words in the row' ($said['chosen question'] -match '\| Will be blocked when you turn blocking on \| Turn on$') $true
    Check 'it no longer says so once it is on' ($said['on status'] -notmatch 'blocking is off') $true
    Check 'one click blocks the app and turns blocking on' ($said['together'] -match '^Alefwall is on \| Turns itself off in a minute if nobody confirms it .* Steam is blocked .*Steam$') $true
    Check 'an account that is no administrator''s is told of both questions' ($said['asked again question'] -match 'Windows will ask you twice') ([bool]$Standard)
    Check 'turning it on blocks it' ($said['on'] -match '^Alefwall is on \| Turns itself off in a minute if nobody confirms it \| Yes, keep blocking .*[^?]$') $true
    Check 'then it asks whether everything still works' ($said['on question'] -match '^true') $true
    Check 'a click beside it is no answer, and neither is a key held too long' "$($said['not yet question'] -match '^true') $($said['too soon question'] -match '^true')" 'True True'
    Check 'yes keeps it on' "$($said['kept question'] -match '^false') $($said['kept'] -match '^Alefwall is on')" 'True True'
    Check '"Turn it off now" does that at once' "$($said['together question'] -match '^true') $($said['not kept'] -match '^Alefwall is off \| Nothing is blocked')" 'True True'
    Check 'the first start asks too' "$($said['begun on question'] -match '^true') $($said['kept at last question'] -match '^false') $($said['kept at last'] -match '^Alefwall is on')" 'True True True'
    Check 'a second one' ($said['two'] -match '2 apps are blocked') $true
    Check 'Undo asks Windows first, and it stays blocked until then' ($said['undoing'] -match '2 apps are blocked .* Windows will ask you before Steam is allowed .*(Steam, Google Chrome|Google Chrome, Steam)$') $true
    Check 'and then takes it back' ($said['undone'] -match '1 app is blocked .* is allowed') $true
    Check 'a pause blocks nothing' ($said['paused'] -match '^Alefwall is paused \| Blocking is back in 5 minutes \| Resume now .*\?$') $true
    Check 'and only one in an hour' ($said['resumed'] -match '^Alefwall is on .*\|  \| Pause works again in \d+ minutes') $true
    Check 'the privacy shield goes on with one click' ($said['shield'] -match 'The privacy shield is on .*shield \[false, false, false\]$') $true
    Check 'and an extra part of it' ($said['shield more'] -match 'part of the privacy shield is on .*shield \[false, true, false\]$') $true
    Check 'that part goes off alone' ($said['shield less'] -match 'part of the privacy shield is off .*shield \[false, false, false\]$') $true
    Check 'and the rest after it' (($said['shield off'] -match 'The privacy shield is off') -and $said['shield off'] -notmatch 'shield \[') $true
    Check 'the rules are saved in a file' "$($said['saved'] -match 'Saved as Alefwall rules.json') $(Test-Path "$mine\Alefwall rules.json")" 'True True'
    Check 'forgotten' ($said['forgotten'] -match 'No app is blocked yet') $true
    Check 'loading shows what is in it first' ($said['loading'] -match 'No app is blocked yet .* new rules') $true
    Check 'and then adds it' ($said['loaded'] -match 'app(s are| is) blocked .* The rules were added') $true
    Check 'an hour' ($said['long pause'] -match '^Alefwall is paused \| Blocking is back in 60 minutes') $true
    Check 'turned off' ($said['turned off'] -match '^Alefwall is off \| Nothing is blocked \| Turn on') $true
    Check 'two apps wait for one question' ($said['unblocking'] -match 'Windows will ask you once for 2 apps .*(Steam\?, Google Chrome\?|Google Chrome\?, Steam\?)$') $true
    Check 'and both are free after it' ($said['allowed'] -match ' 2 apps are allowed .*\| $') $true
    Check 'starting with Off changes nothing' "$($said['begun off'] -match '^Alefwall is off \| Nothing is blocked') $($said['begun off status'] -match ' \| open$')" 'True True'
    Check 'the top of the page names the mode' ($said['begun on status'] -match 'No app is blocked yet\.') $true
    Check 'starting with "Block chosen apps" turns it on' ($said['kept at last'] -match '^Alefwall is on \| No app is blocked yet') $true
    Check 'nobody is asked where somebody has chosen' ($said['not asked status'] -match ' \| open$') $true
    Check 'an app with a rule of its own can be closed to other devices' ($said['port port'] -match '^setup_helper \| 1 \| .*may stop working\. Windows asks you first\.') $true
    Check 'afterwards the same place allows it again' ($said['stopped port'] -match '^setup_helper \| 2 \| .*You stopped other devices connecting to this app\.') $true
    Check 'once the rules were read again, it is kept in' ($said['stopped port'] -match 'No rule of Windows Firewall lets other devices in') $true
    Check 'Settings names the app' ($said['stopped in settings port'] -match '\| setup_helper$') $true
    Check 'both were told' "$($said['stopping'] -match 'are off now') $($said['allowing'] -match 'are on again')" 'True True'
    Check 'all is as before, and what was off stays off' ([IO.File]::ReadAllLines("$folder\firewall.txt") -join '~') ($rules -join '~')
    Check 'the button is back, and Settings names nothing' ($said['port again port'] -match '^setup_helper \| 1 \| .*first\. \| $') $true
    Check 'the pause says until when' ($said['paused status'] -match 'Paused until \d') $true
    }
    Check 'the guard is still well' $guard.HasExited $false
} finally {
    if ($guard -and -not $guard.HasExited) { $guard.StandardInput.Close(); if (-not $guard.WaitForExit(8000)) { $guard.Kill() } }
    foreach ($name in '', '_LIVE', '_DIR', '_GUARD', '_WIDTHS', '_HEIGHT', '_SCALE', '_NET', '_TWO') { [Environment]::SetEnvironmentVariable("ALEFWALL_TRIAL$name", $null) }
    if (Test-Path $folder) { [IO.Directory]::Delete($folder, $true) }
}
"$bad wrong"
exit [int]($bad -gt 0)
