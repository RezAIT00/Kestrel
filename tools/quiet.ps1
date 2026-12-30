# Windows launcher for machines sensitive to high CPU use.
# .\tools\quiet.ps1 cargo test -p kestrel-project
# .\tools\quiet.ps1 .\kestrel.exe dev my-game --build
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'The quiet launcher uses Windows job objects.' }
if ($args.Count -lt 1) {
    throw 'Supply a program and arguments, for example .\tools\quiet.ps1 cargo build'
}

# Job membership lasts until a process exits. Use a child shell so that
# the calling terminal and its other commands never enter the job. Transfer
# an array of strings as data. Do not re-parse paths or arguments as code.
if ($args[0] -ne '--kestrel-quiet-child') {
    $shell = if ($PSVersionTable.PSEdition -eq 'Core') {
        Join-Path $PSHOME 'pwsh.exe'
    } else {
        Join-Path $PSHOME 'powershell.exe'
    }
    $json = ConvertTo-Json -InputObject ([string[]]$args) -Compress
    $payload = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($json))
    & $shell -NoLogo -NoProfile -NonInteractive -File $PSCommandPath --kestrel-quiet-child $payload
    exit $LASTEXITCODE
}

$encoded = [Convert]::FromBase64String($args[1])
$command = [string[]](ConvertFrom-Json -InputObject ([Text.Encoding]::UTF8.GetString($encoded)))
$program = $command[0]
$parameters = @($command | Select-Object -Skip 1)
$worker = Get-Process -Id $PID
$worker.PriorityClass = [Diagnostics.ProcessPriorityClass]::BelowNormal
$mask = $worker.ProcessorAffinity.ToInt64()
for ($bit = 63; $bit -ge 0; $bit--) {
    $candidate = [long]1 -shl $bit
    if (($mask -band $candidate) -ne 0) {
        $one = $candidate
        break
    }
}
if (!$one) { throw 'No processor available' }
$worker.ProcessorAffinity = [IntPtr]$one
if ((Get-Process -Id $PID).ProcessorAffinity.ToInt64() -ne $one) {
    throw 'Could not set single-processor affinity'
}
foreach ($name in @('CARGO_BUILD_JOBS','RUST_TEST_THREADS','RAYON_NUM_THREADS',
        'OMP_NUM_THREADS','OPENBLAS_NUM_THREADS','MKL_NUM_THREADS','KESTREL_QUIET_BUILD')) {
    [Environment]::SetEnvironmentVariable($name,'1','Process')
}

# CpuRate is in hundredths of a percent. ENABLE | HARD_CAP limits the
# aggregate of every process in this job, including compilers and linkers.
# Fail closed if the host's job restrictions prevent setting this rate.
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class KestrelQuietJob {
 [DllImport("kernel32.dll", SetLastError=true)]
 public static extern IntPtr CreateJobObject(IntPtr attributes,string name);
 [DllImport("kernel32.dll", SetLastError=true)]
 public static extern bool SetInformationJobObject(IntPtr job,int kind,ref long info,int size);
 [DllImport("kernel32.dll", SetLastError=true)]
 public static extern bool AssignProcessToJobObject(IntPtr job,IntPtr process);
 [DllImport("kernel32.dll", SetLastError=true)]
 public static extern bool QueryInformationJobObject(IntPtr job,int kind,out long info,int size,IntPtr returned);
}
"@
$env:KESTREL_CPU_JOB="Local\KestrelQuiet-$([guid]::NewGuid().ToString('N'))"
$localJob=[KestrelQuietJob]::CreateJobObject([IntPtr]::Zero,$env:KESTREL_CPU_JOB)
$rateInfo=([long]200 -shl 32) -bor 5
if ($localJob -eq [IntPtr]::Zero -or -not [KestrelQuietJob]::SetInformationJobObject($localJob,15,[ref]$rateInfo,8)) {throw "Could not create the CPU limited job. $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"}
$ownProcess=[Diagnostics.Process]::GetCurrentProcess()
if (-not [KestrelQuietJob]::AssignProcessToJobObject($localJob,$ownProcess.Handle)) {throw "Could not attach this command shell to CPU job. $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"}
[long]$readRate=0
if (-not [KestrelQuietJob]::QueryInformationJobObject($localJob,15,[ref]$readRate,8,[IntPtr]::Zero) -or $readRate -ne $rateInfo) {throw 'Cannot verify the CPU rate limit'}
$env:KESTREL_CPU_RATE='200'

$LASTEXITCODE = 0
& $program @parameters
if ($?) { exit 0 }
if ($LASTEXITCODE) { exit $LASTEXITCODE }
exit 1
