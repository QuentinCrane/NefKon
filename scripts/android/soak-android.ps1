#Requires -Version 7.2
<#
.SYNOPSIS
    30-minute physical Android device soak, memory, thermal, and background/restore harness (Phase 1 Task 2).
.DESCRIPTION
    Monitors an attached Android phone or tablet via ADB while the user (or automated monkey/lifecycle steps)
    edits RAW/JPEG photos continuously. Records Total PSS, Native Heap, Graphics memory, battery temperature,
    thermal status, periodic background/trim-memory/foreground restore cycles, and scans logcat for crashes/ANRs.
#>
[CmdletBinding()]
param(
    [int]$DurationMinutes = 30,
    [int]$IntervalSeconds = 30,
    [string]$PackageName = 'io.github.quentincrane.nefkon.debug',
    [string]$Serial = '',
    [switch]$ExerciseBackgroundRestore
)

$ErrorActionPreference = 'Stop'
$adb = if ($env:ANDROID_HOME) { Join-Path $env:ANDROID_HOME 'platform-tools/adb.exe' } else { 'adb' }
$adbArgs = if ($Serial) { @('-s', $Serial) } else { @() }

function Invoke-Adb {
    param([string[]]$Arguments)
    & $adb @adbArgs @Arguments
}

$devices = (& $adb devices -l) | Where-Object { $_ -match '\bdevice\b' }
if (!$devices) {
    throw 'No connected Android device found via ADB. Connect an ARM64 phone/tablet with USB debugging enabled and retry.'
}

$model = (Invoke-Adb @('shell', 'getprop', 'ro.product.model')).Trim()
$abi = (Invoke-Adb @('shell', 'getprop', 'ro.product.cpu.abi')).Trim()
$sdk = (Invoke-Adb @('shell', 'getprop', 'ro.build.version.sdk')).Trim()
$repo = (Resolve-Path "$PSScriptRoot/../..").Path
$outDir = Join-Path $repo 'artifacts/android/soak'
New-Item -ItemType Directory -Force $outDir | Out-Null
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$csvPath = Join-Path $outDir "soak-$stamp.csv"
$logPath = Join-Path $outDir "logcat-$stamp.txt"

Write-Host "Device: $model ($abi, API $sdk) | Package: $PackageName | Duration: ${DurationMinutes}m" -ForegroundColor Cyan
"timestamp,elapsed_s,total_pss_kb,native_heap_kb,graphics_kb,battery_temp_c,battery_pct,thermal_status,cycle_event" |
    Set-Content -Path $csvPath -Encoding utf8

Invoke-Adb @('logcat', '-c') | Out-Null
Invoke-Adb @('shell', 'monkey', '-p', $PackageName, '-c', 'android.intent.category.LAUNCHER', '1') | Out-Null

$start = Get-Date
$deadline = $start.AddMinutes($DurationMinutes)
$iteration = 0
$peakPss = 0
$peakTemp = 0.0

while ((Get-Date) -lt $deadline) {
    $iteration++
    $elapsed = [int]((Get-Date) - $start).TotalSeconds
    $eventNote = 'steady'

    if ($ExerciseBackgroundRestore -and ($iteration % 4 -eq 0)) {
        Invoke-Adb @('shell', 'input', 'keyevent', 'KEYCODE_HOME') | Out-Null
        Start-Sleep -Seconds 2
        Invoke-Adb @('shell', 'am', 'send-trim-memory', $PackageName, 'RUNNING_LOW') | Out-Null
        Start-Sleep -Seconds 2
        Invoke-Adb @('shell', 'monkey', '-p', $PackageName, '-c', 'android.intent.category.LAUNCHER', '1') | Out-Null
        Start-Sleep -Seconds 2
        $eventNote = 'bg_trim_restore'
    }

    $mem = (Invoke-Adb @('shell', 'dumpsys', 'meminfo', $PackageName)) -join "`n"
    $pss = if ($mem -match 'TOTAL PSS:\s+(\d+)') { [int]$Matches[1] } elseif ($mem -match 'TOTAL\s+(\d+)') { [int]$Matches[1] } else { 0 }
    $nativeKb = if ($mem -match 'Native Heap\s+(\d+)') { [int]$Matches[1] } else { 0 }
    $gfxKb = if ($mem -match 'Graphics\s+(\d+)') { [int]$Matches[1] } else { 0 }
    if ($pss -gt $peakPss) { $peakPss = $pss }

    $bat = (Invoke-Adb @('shell', 'dumpsys', 'battery')) -join "`n"
    $tempC = if ($bat -match 'temperature:\s+(\d+)') { [math]::Round(([double]$Matches[1]) / 10.0, 1) } else { 0.0 }
    $level = if ($bat -match 'level:\s+(\d+)') { [int]$Matches[1] } else { -1 }
    if ($tempC -gt $peakTemp) { $peakTemp = $tempC }

    $therm = (Invoke-Adb @('shell', 'dumpsys', 'thermalservice')) -join "`n"
    $thermalStatus = if ($therm -match 'Current Status:\s+(\S+)') { $Matches[1] } else { 'unknown' }

    $ts = Get-Date -Format 'o'
    "$ts,$elapsed,$pss,$nativeKb,$gfxKb,$tempC,$level,$thermalStatus,$eventNote" | Add-Content -Path $csvPath -Encoding utf8
    Write-Host ("[{0,4}s] PSS={1:N0} KB | Native={2:N0} KB | Gfx={3:N0} KB | Temp={4:N1}C ({5}%) | Thermal={6} | {7}" -f `
        $elapsed, $pss, $nativeKb, $gfxKb, $tempC, $level, $thermalStatus, $eventNote)

    Start-Sleep -Seconds $IntervalSeconds
}

$logcat = Invoke-Adb @('logcat', '-d', '-v', 'time')
$logcat | Set-Content -Path $logPath -Encoding utf8
$crashes = $logcat | Select-String -Pattern ("FATAL EXCEPTION|ANR in $PackageName|SIGSEGV.*$PackageName|SIGABRT.*$PackageName")

Write-Host "`nSoak finished. Peak PSS: ${peakPss} KB | Peak Temp: ${peakTemp}C" -ForegroundColor Cyan
Write-Host "CSV telemetry: $csvPath"
Write-Host "Logcat dump:   $logPath"
if ($crashes) {
    Write-Error ("Detected fatal crash or ANR during soak:`n" + ($crashes | Select-Object -First 10 | Out-String))
}
Write-Host 'Zero fatal crashes or ANRs detected.' -ForegroundColor Green
