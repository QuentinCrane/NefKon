#Requires -Version 7.2
[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
$project=Join-Path $PSScriptRoot '../../apps/android'
Push-Location $project
try {
    $artwork = @{ 'nefkon.png' = 'nefkon.png'; 'nefkon_mark.png' = 'nefkon-menu.png' }
    foreach ($name in $artwork.Keys) {
        $embedded = Join-Path 'app/src/main/res/drawable-nodpi' $name
        $source = Join-Path '../../assets/icons' $artwork[$name]
        if ((Get-FileHash $embedded).Hash -ne (Get-FileHash $source).Hash) {
            throw "Android artwork $name is out of sync. See docs/PRESS.md."
        }
    }
    $bt=Join-Path $env:ANDROID_HOME 'build-tools/36.0.0'
    $reader=Join-Path $env:ANDROID_HOME 'ndk/28.2.13676358/toolchains/llvm/prebuilt/windows-x86_64/bin/llvm-readelf.exe'
    & .\gradlew.bat assembleRelease lintRelease --max-workers=3
    if ($LASTEXITCODE) {throw 'Release build failed'}
    $dir='app/build/outputs/apk/release'
    $metadata=Get-Content "$dir/output-metadata.json" -Raw | ConvertFrom-Json
    $item=$metadata.elements[0]
    if ($metadata.applicationId -ne 'io.github.quentincrane.nefkon' -or $item.outputFile -ne 'app-release.apk') {
        throw 'Expected signed NefKon APK'
    }
    $apk=Join-Path $dir $item.outputFile
    $sign=& "$bt/apksigner.bat" verify --verbose --print-certs $apk
    if ($LASTEXITCODE -or !($sign -match 'certificate SHA-256 digest: 71859d3d980194ee4fa1e5f1cfb70b33d2da2951fb0f93eba83c3fccf09c967f')) {
        throw 'APK does not match the original Android release certificate'
    }
    & "$bt/zipalign.exe" -c -P 16 4 $apk
    if ($LASTEXITCODE) {throw 'Unaligned APK'}
    $zip=[IO.Compression.ZipFile]::OpenRead((Resolve-Path $apk).Path)
    try {
        foreach($abi in 'arm64-v8a','x86_64'){
            if (!$zip.GetEntry("lib/$abi/libnefkon_android.so")) {throw "Missing $abi"}
        }
        if(!$zip.GetEntry('assets/ThirdPartyNotices.txt')){throw 'Notices missing'}
        foreach ($entry in $zip.Entries) {
            if ($entry.FullName -match '\.(p12|jks|keystore|nef|nrw)$|release\.properties|DSC_[0-9]+\.jpg'){throw 'Private file in package'}
            if ($entry.FullName -notmatch '\.so$'){continue}
            $check=Join-Path $project 'app/build/check-elf.so'
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$check,$true)
            $loads=(& $reader -lW $check) -match '^\s*LOAD\s'
            if ($LASTEXITCODE -or !$loads) {throw 'Cannot inspect native library'}
            foreach ($line in $loads) {
                if ([Convert]::ToUInt64(($line.Trim() -split '\s+')[-1],16) -lt 16384) {throw "Unaligned ELF $($entry.FullName)"}
            }
        }
    } finally { $zip.Dispose() }
    $out=New-Item -ItemType Directory -Force '../../artifacts/android/local'
    $name="NefKon-$($item.versionName)-android.apk"
    $dest=Join-Path $out.FullName $name
    Copy-Item -LiteralPath $apk -Destination $dest
    $hash=(Get-FileHash -LiteralPath $dest).Hash.ToLowerInvariant()
    "$hash  $name" | Set-Content "$dest.sha256" -Encoding ascii
    Write-Host "$dest $hash"
} finally {Pop-Location}
