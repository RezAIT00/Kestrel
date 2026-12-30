# Run from the workspace root on a Windows desktop with an OpenGL driver.
[CmdletBinding()]
param(
    [string]$Player = 'target/release/kestrel-player.exe',
    [ValidateRange(720, 100000)][int]$Frames = 900,
    [string]$Output = '.lab/native-bench.json'
)
$ErrorActionPreference = 'Stop'
$binary = (Resolve-Path -LiteralPath $Player).Path
$logs = Join-Path (Get-Location) '.lab'
New-Item -ItemType Directory -Path $logs -Force | Out-Null
function Invoke-PlayerCheck {
    param([string[]]$PlayerArguments)
    $name = [IO.Path]::GetFileName($PlayerArguments[0])
    $outLog = Join-Path $logs "$name-stdout.txt"
    $errLog = Join-Path $logs "$name-stderr.txt"
    $process = Start-Process -FilePath $binary -ArgumentList $PlayerArguments -PassThru -WindowStyle Hidden -WorkingDirectory (Get-Location).Path -RedirectStandardOutput $outLog -RedirectStandardError $errLog
    # Windows PowerShell 5 needs an open process handle to retain ExitCode.
    $null = $process.Handle
    if (!$process.WaitForExit(120000)) {
        $process.Kill()
        throw "Timed out after 120 seconds testing $name"
    }
    $process.WaitForExit()
    $content = Get-Content -LiteralPath $outLog -Raw
    $errors = Get-Content -LiteralPath $errLog -Raw
    if ($process.ExitCode -ne 0 -or !$content -or $errors) {
        throw "Failed to run $name. Exit code $($process.ExitCode) $errors $content"
    }
    return $content
}

$games = 'beacon', 'starwake', 'mosslight', 'sunstep', 'ridgeline', 'relay', 'vault'
$results = foreach ($name in $games + @('yard', 'pinfall')) {
    $options = @($name, '--bench', "$Frames")
    if ($name -in $games) { $options += '--autoplay' }
    $raw = Invoke-PlayerCheck $options
    $result = $raw | ConvertFrom-Json
    if ($result.frames -ne $Frames -or $result.ticks -ne $Frames -or $result.measured_frames -ne ($Frames-60) -or
        $result.errors.Count -or $result.script_faults -or $result.draws -lt 1 -or $result.triangles -lt 1 -or
        $result.p50_ms -le 0 -or $result.fps -le 0 -or ($name -in $games -and !$result.complete) -or
        ($name -eq 'starwake' -and $result.post_passes -ne 4)) {
        throw "Unexpected measurement for $name. $raw"
    }
    Write-Host ('PASS {0,-16} {1,8:F1} fps, median {2:F3} ms, p95 {3:F3} ms' -f $result.scene,$result.fps,$result.p50_ms,$result.p95_ms)
    $result
}
$edit = Invoke-PlayerCheck @('samples/beacon.kestrel.json', '--watch', '--edit', '--frames', '24')
if ($edit -notmatch 'frames=24 ticks=0 .*errors=0') { throw "Editor check failed. $edit" }
Write-Host 'PASS editor and file watch startup'
[ordered]@{
    timestamp = (Get-Date).ToUniversalTime().ToString('o')
    binary = $binary
    os = (Get-CimInstance -ClassName Win32_OperatingSystem).Caption
    cpu = (Get-CimInstance -ClassName Win32_Processor).Name
    display_adapters = @(Get-CimInstance -ClassName Win32_VideoController | Select-Object Name,DriverVersion)
    samples = $results
} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Output -Encoding UTF8
