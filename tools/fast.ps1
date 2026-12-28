<# How much memory and processor the service needs while a very fast download runs. The events are
made up and go through the real counting, in a practice folder. What Windows itself needs to
hand real events over isn't in it. Needs the trial build of the service.

Many processors have fast cores and small ones, and the same work takes much longer on a small one. Windows
chooses, and not the same each time. So this looks at both by themselves and judges the work for each event on
the fast ones, which hardly changes from day to day. The 0.5 % is for real use, measured with the installed one.

Usage: fast.ps1 [-Speeds 70,125] [-Links 300] [-Seconds 600] [-Most 340]
With -Stream it is live video in small packets through a mesh network, and the speeds are megabits.
-Window is a trial build of the window that may then talk to it from the same folder. #>
param([int[]]$Speeds = @(70, 125), [int]$Links = 300, [int]$Seconds = 600, [switch]$Stream, [string]$Window, [int]$Most = 340)
$ErrorActionPreference = 'Stop'
$top = Split-Path $PSScriptRoot; $bad = 0
# Windows' clock ticks are too coarse for this little work.
Add-Type -Namespace Win -Name Work -MemberDefinition '[DllImport("kernel32.dll")] public static extern bool QueryProcessCycleTime(IntPtr process, out ulong cycles);'
Add-Type -Path "$PSScriptRoot\TestDesktop.cs" -ReferencedAssemblies System.Drawing
$rate = [TestDesktop]::CyclesPerSecond()
# Which cores are fast, as Windows lists them. All are, if there is only one kind.
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Cores {
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool GetSystemCpuSetInformation(IntPtr at, int size, out int need, IntPtr process, uint flags);
  public static ulong[] Kinds() { int need; GetSystemCpuSetInformation(IntPtr.Zero, 0, out need, IntPtr.Zero, 0); var b = Marshal.AllocHGlobal(need); try {
    if (!GetSystemCpuSetInformation(b, need, out need, IntPtr.Zero, 0)) throw new Exception("cores: " + Marshal.GetLastWin32Error());
    int best = 0; for (int at = 0; at < need; at += Marshal.ReadInt32(b, at)) best = Math.Max(best, Marshal.ReadByte(b, at + 18));
    ulong fast = 0, small = 0; for (int at = 0; at < need; at += Marshal.ReadInt32(b, at)) { ulong bit = 1UL << Marshal.ReadByte(b, at + 14); if (Marshal.ReadByte(b, at + 18) == best) fast |= bit; else small |= bit; }
    return new[] { fast, small }; } finally { Marshal.FreeHGlobal(b); } } }
'@
$kinds = [Cores]::Kinds(); $places = @([pscustomobject]@{ Name = 'fast cores'; Mask = $kinds[0] }); if ($kinds[1]) { $places += [pscustomobject]@{ Name = 'small cores'; Mask = $kinds[1] } }
function Get-Cycles($Of) { $cycles = [uint64]0; [void][Win.Work]::QueryProcessCycleTime($Of.Handle, [ref]$cycles); $cycles }
$running = foreach ($place in $places) { foreach ($speed in $Speeds) {
    $name = "fast-$PID-$speed$(if ($place.Name -ne 'fast cores') { '-small' })"; $folder = Join-Path $top "target\$name"; [void][IO.Directory]::CreateDirectory($folder)
    Copy-Item "$top\target\counter-trial\release\alefwall-service.exe" $folder
    if ($Window) { Copy-Item $Window "$folder\alefwall.exe" }
    [IO.File]::WriteAllLines("$folder\sha256.txt", [string[]]$(foreach ($file in Get-ChildItem "$folder\*.exe") { "$((Get-FileHash $file).Hash.ToLower()) *$($file.Name)" }))
    $how = [Diagnostics.ProcessStartInfo]::new("$folder\alefwall-service.exe", "--practice `"$folder`" alefwall-$name")
    $how.UseShellExecute = $false; $how.CreateNoWindow = $true; $how.RedirectStandardInput = $true; $how.RedirectStandardOutput = $true
    $how.EnvironmentVariables['ALEFWALL_SERVICE_TEST'] = "$(if ($Stream) { 'stream' } else { 'fast' }):$speed"; $how.EnvironmentVariables['ALEFWALL_SERVICE_LINKS'] = "$Links"
    $service = [Diagnostics.Process]::Start($how); $service.ProcessorAffinity = [IntPtr][long]$place.Mask
    [pscustomobject]@{ Speed = $speed; Place = $place.Name; Folder = $folder; Service = $service; Sizes = [Collections.Generic.List[double]]::new(); Before = $null }
} }
try {
    # Starting up is not what this is about.
    Start-Sleep -Seconds 5
    $time = [Diagnostics.Stopwatch]::StartNew()
    foreach ($one in $running) { $one.Before = Get-Cycles $one.Service }
    while ($time.Elapsed.TotalSeconds -lt $Seconds) {
        Start-Sleep -Milliseconds 500
        foreach ($one in $running) {
            if ($one.Service.HasExited) { throw "the service ended by itself at $($one.Speed) MB/s" }
            $one.Service.Refresh(); $one.Sizes.Add($one.Service.PrivateMemorySize64 / 1MB)
        }
    }
    foreach ($one in $running) {
        $busy = ((Get-Cycles $one.Service) - $one.Before) / $rate / $time.Elapsed.TotalSeconds * 100
        $size = $one.Sizes | Measure-Object -Average -Maximum; $tenth = [int]($one.Sizes.Count / 10)
        $first = ($one.Sizes | Select-Object -First $tenth | Measure-Object -Average).Average; $end = ($one.Sizes | Select-Object -Last $tenth | Measure-Object -Average).Average
        "{0} $(if ($Stream) { 'Mbit/s of video' } else { 'MB/s' }), {1} connections: {2:n1} MB, {3:n1} at most, {4:n1} at first and {5:n1} at the end; {6:n2} % of one core on the {7}" -f $one.Speed, $Links, $size.Average, $size.Maximum, $first, $end, $busy, $one.Place
        if ($size.Maximum -gt 10) { $bad++; '  WRONG: more than 10 MB' }
        $one.Service.StandardInput.Close(); $said = $one.Service.StandardOutput.ReadToEnd().Trim(); [void]$one.Service.WaitForExit(8000)
        "  $said"
        if ($said -notmatch '(\d+) bytes given, (\d+) counted' -or $Matches[1] -ne $Matches[2]) { $bad++; '  WRONG: not every byte was counted' }
        if ($said -match '(\d+) events in (\d+) s') {
            $work = $busy / 100 * $rate / ([double]$Matches[1] / [double]$Matches[2]); "  {0:n0} cycles for each event" -f $work
            if ($work -gt $Most -and $one.Place -eq 'fast cores' -and -not $Stream) { $bad++; "  WRONG: more than $Most" }
        }
    }
} finally {
    foreach ($one in $running) {
        if (-not $one.Service.HasExited) { $one.Service.Kill(); [void]$one.Service.WaitForExit(5000) }
        if (Test-Path $one.Folder) { [IO.Directory]::Delete($one.Folder, $true) }
    }
}
"$bad wrong"
exit [int]($bad -gt 0)
