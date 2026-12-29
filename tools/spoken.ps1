<# What a screen reader finds while an app is blocked and blocking goes on, in the real window on
a Windows desktop that is never shown, with the practice guard. Needs the trial builds of both. #>
$ErrorActionPreference = 'Stop'
$top = Split-Path $PSScriptRoot; $folder = "$top\target\practice-spoken-$PID"; $pipe = "alefwall-spoken-$PID"; $guard = $null; $bad = 0
function Check([string]$What, $Got, $Want) { if ("$Got" -ceq "$Want") { "ok    $What" } else { $script:bad++; "WRONG ${What}: got '$Got', want '$Want'" } }
Add-Type -Path "$PSScriptRoot\TestDesktop.cs" -ReferencedAssemblies System.Drawing
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase
Add-Type -ReferencedAssemblies UIAutomationClient, UIAutomationTypes, WindowsBase -TypeDefinition @'
using System; using System.Collections.Generic; using System.Threading; using System.Windows.Automation; using System.Runtime.InteropServices;
public static class Spoken {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr OpenDesktopW(string n, int f, bool i, uint a);
  [DllImport("user32.dll")] static extern bool SetThreadDesktop(IntPtr d);
  public static T There<T>(string desk, Func<T> work) {
    T r = default(T); Exception x = null;
    var t = new Thread(() => { try { if (!SetThreadDesktop(OpenDesktopW(desk, 0, false, 0x10000000))) throw new Exception("desktop"); r = work(); } catch (Exception e) { x = e; } });
    t.SetApartmentState(ApartmentState.MTA); t.Start(); t.Join(); if (x != null) throw x; return r;
  }
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr d, Each e, IntPtr l);
  [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h, out int p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowTextLengthW(IntPtr h);
  static AutomationElement Window(int pid) { var f = IntPtr.Zero; EnumDesktopWindows(IntPtr.Zero, (h, l) => { int p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h) && GetWindowTextLengthW(h) > 0) f = h; return true; }, IntPtr.Zero); return AutomationElement.FromHandle(f); }
  static AutomationElementCollection All(int pid) { return Window(pid).FindAll(TreeScope.Descendants, Condition.TrueCondition); }
  public static string[] Names(string desk, int pid) {
    return There(desk, () => { var l = new List<string>(); foreach (AutomationElement e in All(pid)) { var c = e.Current; object p; string on = e.TryGetCurrentPattern(TogglePattern.Pattern, out p) ? " [" + ((TogglePattern)p).Current.ToggleState + "]" : ""; l.Add(c.ControlType.ProgrammaticName.Replace("ControlType.", "") + ": " + c.Name + on + (c.HasKeyboardFocus ? " <focus>" : "")); } return l.ToArray(); });
  }
  public static bool Do(string desk, int pid, string name) {
    return There(desk, () => { foreach (AutomationElement e in All(pid)) { if (!e.Current.Name.StartsWith(name)) continue; object p; if (e.TryGetCurrentPattern(TogglePattern.Pattern, out p)) { ((TogglePattern)p).Toggle(); return true; } if (e.TryGetCurrentPattern(InvokePattern.Pattern, out p)) { ((InvokePattern)p).Invoke(); return true; } if (e.TryGetCurrentPattern(ExpandCollapsePattern.Pattern, out p)) { ((ExpandCollapsePattern)p).Expand(); return true; } } return false; });
  }
}
'@
$env:ALEFWALL_TEST_NAME = "-spoken$PID"
[TestDesktop]::Begin("$top\target\STOP-TESTS", 3, 150)
try {
    [void][IO.Directory]::CreateDirectory("$folder\mine")
    Copy-Item "$top\target\counter-trial\release\alefwall-guard.exe", "$top\target\trial\release\alefwall.exe" $folder
    [IO.File]::WriteAllLines("$folder\sha256.txt", [string[]]@('alefwall-guard.exe', 'alefwall.exe' | ForEach-Object { "$((Get-FileHash "$folder\$_").Hash.ToLower()) *$_" }))
    $how = [Diagnostics.ProcessStartInfo]::new("$folder\alefwall-guard.exe", "--practice `"$folder`" $pipe"); $how.UseShellExecute = $false; $how.CreateNoWindow = $true; $how.RedirectStandardInput = $true
    $guard = [Diagnostics.Process]::Start($how); Start-Sleep -Milliseconds 400
    $env:ALEFWALL_TRIAL = 'idle'; $env:ALEFWALL_TRIAL_LIVE = 'counting'; $env:ALEFWALL_TRIAL_DIR = "$folder\mine"; $env:ALEFWALL_TRIAL_GUARD = "$folder|$pipe"
    $desk = "AlefwallTest-spoken$PID"
    $id = [TestDesktop]::Launch("$folder\alefwall.exe"); Start-Sleep 4
    $all = { [Spoken]::Names($desk, $id) }
    $first = & $all; $row = ($first | Where-Object { $_ -match 'Google Chrome' }) -join "`n"
    "--- before ($(@($first).Count))"; $row; if (-not $row) { $first | Select-Object -First 15 }
    $switch = ($first | Where-Object { $_ -match 'Google Chrome.*\[' } | Select-Object -First 1) -replace '^\w+: ' -replace ' \[\w+\].*$'
    Check 'the row has a switch with the name of the app' ([bool]$switch) $true
    [void][Spoken]::Do($desk, $id, $switch); Start-Sleep 2
    $asked = & $all; "--- asked"; $asked | Where-Object { $_ -match 'Blocking is off|and turn on|mark it' }
    Check 'the question is read whole, and the main button has the focus' "$([bool]($asked -match '^Group: Blocking is off\. Turn it on now\?')) $([bool]($asked -match '^Button: Block Google Chrome and turn on <focus>'))" 'True True'
    [void][Spoken]::Do($desk, $id, 'Only mark it for later'); Start-Sleep 2
    $marked = & $all; "--- marked"; $marked | Where-Object { $_ -match 'Google Chrome|marked' }
    Check 'a marked app is never read as blocked' "$([bool]($marked -match 'Will be blocked when you turn blocking on')) $([bool]($marked -match 'Google Chrome.*(is blocked|, blocked)'))" 'True False'
    Check 'the top line is read' ([bool]($marked -match '1 app is marked, but blocking is off')) $true
    [void][Spoken]::Do($desk, $id, 'Turn on'); Start-Sleep 3
    $sure = & $all; "--- on"; $sure | Where-Object { $_ -match 'working|keep blocking|Turn it off' }
    Check 'then the second question, with its button' "$([bool]($sure -match '^Group: Is everything still working\?.*within a minute')) $([bool]($sure -match '^Button: Yes, keep blocking <focus>'))" 'True True'
    [void][Spoken]::Do($desk, $id, 'Yes, keep blocking'); Start-Sleep 2
    $kept = & $all; "--- kept"; $kept | Where-Object { $_ -match 'blocked|working' }
    Check 'the question is gone, and the top line says that one app is blocked' "$([bool]($kept -match 'Is everything')) $([bool]($kept -match 'Blocking 1 app'))" 'False True'
    # Blocked apps stand below the active ones, so go to them as a person would.
    [void][Spoken]::Do($desk, $id, 'Show:'); Start-Sleep 1
    $menu = & $all; "--- show"; $menu | Where-Object { $_ -match 'All \(|Blocked|Hidden|Hide|Worth|As a list' }
    Check 'the choices are read, with the numbers' "$([bool]($menu -match ': Blocked \(1\)')) $([bool]($menu -match ': Hidden \(0\)')) $([bool]($menu -match ': As a list'))" 'True True True'
    [void][Spoken]::Do($desk, $id, 'Blocked ('); Start-Sleep 1
    $only = & $all; "--- blocked"; $only | Where-Object { $_ -match 'Google Chrome|Show:' }
    Check 'and there the app is read as blocked' ([bool]($only -match 'Google Chrome.*[Bb]locked')) $true
    Check '"Turn off" is beside the pause' "$([bool]($kept -match '^Button: Pause for 5 minutes')) $([bool]($kept -match '^Button: Turn off$'))" 'True True'
    Check 'nothing was seen on the normal desktop' ([TestDesktop]::SeenByUser) 0
} finally {
    [TestDesktop]::End()
    if ($guard -and -not $guard.HasExited) { $guard.StandardInput.Close(); if (-not $guard.WaitForExit(8000)) { $guard.Kill() } }
    if (Test-Path $folder) { [IO.Directory]::Delete($folder, $true) }
}
"$bad wrong"
exit [int]($bad -gt 0)
