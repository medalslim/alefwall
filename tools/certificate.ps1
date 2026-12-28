<# Opens Windows' certificate window the way "Show certificate" does, on a desktop that is never
shown, and looks whether it connects to anything. Needs the test build; see smooth.ps1. #>
param([string[]]$Files = @("$env:SystemRoot\explorer.exe", "$env:ProgramFiles\Git\cmd\git.exe"))
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot; $exe = "$root\target\trial\release\alefwall.exe"
$folder = "$root\target\certificate-test"; New-Item -ItemType Directory -Force $folder | Out-Null
$env:ALEFWALL_TEST_NAME = "-certificate$PID"; $env:ALEFWALL_TRIAL = 'certificate'; $env:ALEFWALL_TRIAL_DIR = $folder
Add-Type -Path (Join-Path $PSScriptRoot 'TestDesktop.cs') -ReferencedAssemblies System.Drawing
[TestDesktop]::Title = 'Certificate'
$bad = 0
[TestDesktop]::Begin("$root\target\STOP-TESTS", 6, 90)
try {
    foreach ($file in $Files | Where-Object { Test-Path $_ }) {
        $env:ALEFWALL_TRIAL_FILE = $file
        $id = [TestDesktop]::Launch($exe); $time = [Diagnostics.Stopwatch]::StartNew()
        for ($i = 0; $i -lt 100 -and [TestDesktop]::Where($id) -eq 'none'; $i++) { Start-Sleep -Milliseconds 50 }
        "$(Split-Path $file -Leaf): opened after $($time.ElapsedMilliseconds) ms, $([TestDesktop]::Where($id))"
        if ([TestDesktop]::Where($id) -eq 'none') { $bad++; continue }
        $seen = 0
        while ($time.Elapsed.TotalSeconds -lt 10) {
            $seen += @(Get-NetTCPConnection -OwningProcess $id -ErrorAction SilentlyContinue).Count + @(Get-NetUDPEndpoint -OwningProcess $id -ErrorAction SilentlyContinue).Count
            Start-Sleep -Milliseconds 100
        }
        [void][TestDesktop]::ColoursNow($id, "$folder\$([IO.Path]::GetFileNameWithoutExtension($file)).png")
        $loaded = (Get-Process -Id $id).Modules.ModuleName | Where-Object { $_ -match '^(winhttp|wininet|cryptnet|urlmon)' }
        "  connections seen in 10 s: $seen; memory $([math]::Round((Get-Process -Id $id).PrivateMemorySize64 / 1MB, 1)) MB; loaded: $($loaded -join ', ')"
        $bad += [int]($seen -gt 0)
    }
} finally { [TestDesktop]::End() }
"test windows on the normal desktop: $([TestDesktop]::SeenByUser)"
exit [int]($bad -gt 0)
