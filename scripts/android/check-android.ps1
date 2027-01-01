#Requires -Version 7.2
<#
.SYNOPSIS
    Unified Android regression check script (Phase 4 Task 11).
.DESCRIPTION
    Runs:
      1. Rust cross-target checks for arm64-v8a & x86_64 JNI libraries
      2. Rust nefkon-android bridge unit tests + nefkon-core color & android_delivery tests
      3. Full Android JVM unit test suite + cross-language TOML serializer fixture roundtrip
      4. Android lintDebug
      5. Optional full dual-ABI debug APK build & 16 KB ELF alignment verification (-BuildApk)
#>
[CmdletBinding()]
param(
    [switch]$Offline,
    [switch]$BuildApk
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path "$PSScriptRoot/../..").Path
$androidDir = Join-Path $repo 'apps/android'

function Ensure-WindowsMsvcEnv {
    if (-not $IsWindows) { return }
    if ($env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER -and $env:LIB) { return }
    $msvcRoot = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC'
    $kitRoot = 'C:\Program Files (x86)\Windows Kits\10\Lib'
    if ((Test-Path $msvcRoot) -and (Test-Path $kitRoot)) {
        $msvc = (Get-ChildItem $msvcRoot -Directory | Sort-Object Name -Descending | Select-Object -First 1).FullName
        $kit = (Get-ChildItem $kitRoot -Directory | Sort-Object Name -Descending | Select-Object -First 1).FullName
        if ($msvc -and $kit) {
            $env:LIB = "$msvc\lib\x64;$kit\um\x64;$kit\ucrt\x64"
            $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = "$msvc\bin\Hostx64\x64\link.exe"
        }
    }
}

Ensure-WindowsMsvcEnv

Push-Location $repo
try {
    Write-Host '=== [1/5] Rust Android JNI cross-target check (arm64-v8a + x86_64) ===' -ForegroundColor Cyan
    cargo check --locked -p nefkon-android --target aarch64-linux-android --target x86_64-linux-android
    if ($LASTEXITCODE) { throw 'Rust Android target check failed' }

    Write-Host '=== [2/5] Rust nefkon-android & nefkon-core delivery/color tests ===' -ForegroundColor Cyan
    cargo test --locked -p nefkon-android --tests
    if ($LASTEXITCODE) { throw 'nefkon-android tests failed' }
    cargo test --locked -p nefkon-core --lib color::tests
    if ($LASTEXITCODE) { throw 'nefkon-core color tests failed' }
    cargo test --locked -p nefkon-core --test android_delivery
    if ($LASTEXITCODE) { throw 'nefkon-core android_delivery tests failed' }

    $gradleArgs = @('--max-workers=3')
    if ($Offline) { $gradleArgs += '--offline' }

    Write-Host '=== [3/5] Android JVM unit tests & cross-language v2 TOML fixture roundtrip ===' -ForegroundColor Cyan
    $fixtureDir = Join-Path ([IO.Path]::GetTempPath()) ("nefkon-interop-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force $fixtureDir | Out-Null
    $prevFixture = $env:NEFKON_INTEROP_FIXTURE_DIR
    $env:NEFKON_INTEROP_FIXTURE_DIR = $fixtureDir
    try {
        Push-Location $androidDir
        try {
            & .\gradlew.bat testDebugUnitTest --tests 'io.github.quentincrane.nefkon.RecipeInteropFixtureTest.exportActualAndroidSerializerFixture' -x buildNative @gradleArgs
            if ($LASTEXITCODE) { throw 'Android interop fixture export failed' }
        } finally { Pop-Location }

        cargo test --locked -p nefkon-core --test android_delivery actual_jvm_recipe_roundtrips_through_desktop_serializer -- --ignored
        if ($LASTEXITCODE) { throw 'Rust desktop interop fixture verification failed' }

        Push-Location $androidDir
        try {
            & .\gradlew.bat testDebugUnitTest -x buildNative @gradleArgs
            if ($LASTEXITCODE) { throw 'Android unit tests failed' }
        } finally { Pop-Location }
    } finally {
        $env:NEFKON_INTEROP_FIXTURE_DIR = $prevFixture
        Remove-Item -Recurse -Force $fixtureDir -ErrorAction SilentlyContinue
    }

    Write-Host '=== [4/5] Android lintDebug ===' -ForegroundColor Cyan
    Push-Location $androidDir
    try {
        & .\gradlew.bat lintDebug -x buildNative @gradleArgs
        if ($LASTEXITCODE) { throw 'Android lintDebug failed' }

        if ($BuildApk) {
            Write-Host '=== [5/5] Full dual-ABI assembleDebug & ELF alignment check ===' -ForegroundColor Cyan
            & .\gradlew.bat assembleDebug @gradleArgs
            if ($LASTEXITCODE) { throw 'assembleDebug failed' }
            $apk = Join-Path $androidDir 'app/build/outputs/apk/debug/app-debug.apk'
            if (!(Test-Path $apk)) { throw "Expected APK missing at $apk" }
            $reader = Join-Path $env:ANDROID_HOME 'ndk/28.2.13676358/toolchains/llvm/prebuilt/windows-x86_64/bin/llvm-readelf.exe'
            $zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $apk).Path)
            try {
                foreach ($abi in 'arm64-v8a', 'x86_64') {
                    $entry = $zip.GetEntry("lib/$abi/libnefkon_android.so")
                    if (!$entry) { throw "Missing $abi library in debug APK" }
                    if (Test-Path $reader) {
                        $tmpSo = Join-Path ([IO.Path]::GetTempPath()) "nefkon-check-$abi.so"
                        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $tmpSo, $true)
                        $loads = (& $reader -lW $tmpSo) -match '^\s*LOAD\s'
                        Remove-Item -Force $tmpSo -ErrorAction SilentlyContinue
                        foreach ($line in $loads) {
                            if ([Convert]::ToUInt64(($line.Trim() -split '\s+')[-1], 16) -lt 16384) {
                                throw "Unaligned 16 KB ELF LOAD segment in $abi"
                            }
                        }
                    }
                }
                if (!$zip.GetEntry('assets/ThirdPartyNotices.txt')) { throw 'ThirdPartyNotices.txt missing from APK' }
            } finally { $zip.Dispose() }
            Write-Host ("Verified APK: $apk ({0:N0} bytes)" -f (Get-Item $apk).Length) -ForegroundColor Green
        } else {
            Write-Host '=== [5/5] Skipped full APK packaging (pass -BuildApk to verify dual-ABI APK) ===' -ForegroundColor Yellow
        }
    } finally { Pop-Location }

    Write-Host 'ALL ANDROID REGRESSION CHECKS PASSED.' -ForegroundColor Green
} finally {
    Pop-Location
}
