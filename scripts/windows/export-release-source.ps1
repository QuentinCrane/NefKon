#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$OutputDirectory,[Parameter(Mandatory)][string]$BuildDirectory)
$ErrorActionPreference='Stop'
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$build=(Resolve-Path -LiteralPath $BuildDirectory).Path
if(Test-Path -LiteralPath $OutputDirectory){throw 'Choose new source-kit output'}
$out=(New-Item -Type Directory $OutputDirectory).FullName
$stage=(New-Item -Type Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-source-kit-'+[guid]::NewGuid().ToString('N')))).FullName
$root=(New-Item -Type Directory (Join-Path $stage 'NefKon-source')).FullName
Push-Location $repo
try{
    $files=@(git ls-files -- crates apps/desktop assets/icons Cargo.toml Cargo.lock)
    $files+=@('packaging/windows/VERSION','packaging/windows/nefkon.ico','packaging/windows/setup-unified.nsi','packaging/windows/SetupUnified.cs','packaging/windows/SetupUnified.xaml','scripts/windows/build-unified-setup-ui.ps1','docs/media/cover.png','scripts/z30_denoise.py','scripts/ai_ort_backend.py','scripts/check_ai_helpers.py','.gitattributes','scripts/windows/package-unified.ps1','scripts/windows/build-edition-binaries.ps1','scripts/windows/export-release-source.ps1','scripts/windows/Build-Local-Provider.ps1','scripts/windows/check-unified-setup.ps1','scripts/windows/check-unified-provider-ui-final.ps1','scripts/windows/check-native-phase-ui.ps1','scripts/windows/check-native-compact.ps1','scripts/windows/check-native-ai-cancel.ps1','scripts/windows/check-ai-workflow.ps1','scripts/windows/check-motion-settings.ps1','scripts/windows/check-viewer-zoom-ux.ps1','scripts/windows/check-native-snap-hit.ps1','scripts/windows/check-native-detail.py','scripts/windows/reference-ui-helpers.ps1','scripts/windows/trial-window.ps1','scripts/common/collect-notices.ps1','docs/CONNECT_LOCAL_PROVIDER.md','docs/SDK_USER_GUIDE.md','docs/SMART_MASK_USER_GUIDE.md','scripts/windows/check-smart-mask-ui.ps1','scripts/windows/check-smart-mask-assets.py','scripts/windows/check-smart-mask-handoff.ps1','scripts/windows/check-smart-mask-speed.ps1','docs/media/sdk-guide-steps.png','docs/media/sdk-guide-ready.png','docs/media/sdk-guide-native.png')
    $files=@($files|Sort-Object -Unique)
    foreach($name in $files){
        if($name -match '(^research/|^artifacts/|(^|/)target/|\.NEF$|\.NRW$|\.onnx$|\.pth$|\.dll$|\.lib$|\.exe$|\.nlf$|prm\.bin$)'){throw "Forbidden source candidate path $name"}
        git cat-file -e "HEAD:$name" 2>$null
        if($LASTEXITCODE){throw "Source is not committed: $name"}
    }
    # Export the exact committed revision, not unrelated local dirty files
    # or one platform's in-flight worktree. git preserves binary content.
    $committed=Join-Path $stage 'committed.zip'
    git archive --format=zip --output=$committed HEAD -- $files
    if($LASTEXITCODE){throw 'Source archive failed'}
    Expand-Archive -LiteralPath $committed -DestinationPath $root
    foreach($name in $files){if(!(Test-Path -LiteralPath (Join-Path $root $name) -PathType Leaf)){throw "Missing committed input $name"}}
    $provenancePath=Join-Path $build 'build-provenance.json'
    if(!(Test-Path -LiteralPath $provenancePath)){throw 'Run build-edition-binaries.ps1 first to capture exact build provenance'}
    $provenance=Get-Content -LiteralPath $provenancePath -Raw|ConvertFrom-Json
    $sourceRev=(git rev-parse HEAD).Trim()
    if($provenance.schema-ne1 -or $provenance.revision-ne$sourceRev -or $provenance.app_sha256-ne(Get-FileHash "$build\nefkon.exe").Hash -or $provenance.lab_sha256-ne(Get-FileHash "$build\nefkon-lab.exe").Hash){throw 'Binaries and committed source revision do not match build provenance'}
    foreach($record in $provenance.inputs){
        if($record.name-match '(^research/|^artifacts/|(^|/)target/|\.NEF$|\.NRW$|\.onnx$|\.pth$|\.dll$|\.lib$|\.exe$|\.nlf$|prm\.bin$)'){throw 'Invalid provenance input'}
        $file=Join-Path $root $record.name
        if(!(Test-Path -LiteralPath $file -PathType Leaf) -or (Get-Item -LiteralPath $file).Length-ne$record.bytes -or (Get-FileHash -LiteralPath $file).Hash-ne$record.sha256){throw "Source kit does not exactly match actual build input $($record.name)"}
    }
    Copy-Item -LiteralPath $provenancePath -Destination (Join-Path $root 'BUILD-PROVENANCE.json')
    $meta=cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc
    if($LASTEXITCODE){throw 'Cannot produce dependency license metadata'}
    $m=$meta|ConvertFrom-Json
    $deps=@($m.packages|Where-Object source|Sort-Object name,version|ForEach-Object {[pscustomobject]@{name=$_.name;version=$_.version;license=$_.license;repository=$_.repository}})
    $deps|Export-Csv -NoTypeInformation (Join-Path $out 'dependency-licenses.csv') -Encoding utf8
    $review=@($deps|Where-Object {$_.license -match '(LGPL|AGPL|(^|[ (])GPL|MPL|EPL|CDDL)' -or !$_.license})
    $review|Export-Csv -NoTypeInformation (Join-Path $out 'license-review.csv') -Encoding utf8
    # Cargo's package license field does not enumerate embedded font licenses.
    $font=$m.packages|Where-Object {$_.name-eq'epaint_default_fonts'}
    if(@($font).Count-ne1){throw 'Expected bundled epaint font package'}
    $fontRoot=Join-Path (Split-Path $font.manifest_path -Parent) 'fonts'
    $fontOut=(New-Item -Type Directory (Join-Path $out 'embedded-font-notices')).FullName
    @('Hack-Regular.txt','OFL.txt','UFL.txt','emoji-icon-font-mit-license.txt')|ForEach-Object{
        $file=Join-Path $fontRoot $_;if(!(Test-Path -LiteralPath $file)){throw "Missing font notice $_"}
        Copy-Item -LiteralPath $file -Destination $fontOut
        [pscustomobject]@{crate='epaint_default_fonts';version=$font.version;file=$_;sha256=(Get-FileHash -LiteralPath $file).Hash}
    }|Export-Csv -NoTypeInformation -Encoding utf8 (Join-Path $out 'embedded-asset-licenses.csv')
    $dep=$m.packages|Where-Object {$_.name-eq'rawler'}
    if(@($dep).Count-ne1){throw 'Unexpected rawler source version'}
    $registryIndex=Split-Path (Split-Path $dep.manifest_path -Parent) -Parent
    $registryRoot=Split-Path (Split-Path $registryIndex -Parent) -Parent
    $cratePath=Join-Path $registryRoot ('cache\'+(Split-Path $registryIndex -Leaf)+'\rawler-'+$dep.version+'.crate')
    $lock=Get-Content Cargo.lock -Raw
    $record=[regex]::Match($lock,'(?ms)^name = "rawler"\s*\r?\nversion = "'+[regex]::Escape($dep.version)+'"\s*\r?\nsource = "[^"]+"\s*\r?\nchecksum = "([0-9a-f]{64})"')
    if(!$record.Success){throw 'Expected exact rawler crate checksum not found'}
    $hash=(Get-FileHash -LiteralPath $cratePath).Hash.ToLowerInvariant()
    if($hash-ne$record.Groups[1].Value){throw 'rawler exact crate source hash differs from Cargo.lock'}
    $third=(New-Item -Type Directory (Join-Path $root 'third-party')).FullName
    Copy-Item -LiteralPath $cratePath -Destination $third
    Copy-Item -LiteralPath (Join-Path (Split-Path $dep.manifest_path -Parent) 'LICENSE') -Destination (Join-Path $third 'rawler-LICENSE.txt')
    @"
NefKon Windows corresponding build-source candidate.
Git base: $sourceRev
Every actual build input byte hash matches this committed archive.
Binary hashes and all input hashes are recorded in BUILD-PROVENANCE.json.
Exact cached rawler LGPL source archive SHA-256: $hash
App SHA-256: $((Get-FileHash "$build\nefkon.exe").Hash)
Lab SHA-256: $((Get-FileHash "$build\nefkon-lab.exe").Hash)
Toolchain: $(& rustc --version)
Cargo: $(& cargo --version)

Build on Windows x64 with Rust MSVC and Windows SDK rc.exe:
  cargo build --locked --release --bin nefkon --bin nefkon-lab
Use Cargo.lock and the verified crate source. To exercise LGPL relinking,
extract the bundled rawler crate into third-party/rawler-0.8.0 and set the
root Cargo.toml patch.crates-io entry rawler = { path = "third-party/rawler-0.8.0" }.
Then update the local lock offline and rebuild with your modifications.
The corresponding LGPL library remains covered by its original license.
Source/build snapshot is a local candidate for review; this does not select
the application's own license, grant additional SDK rights or certify
redistribution requirements have been satisfied. No proprietary SDK runtime,
private adapter, photos or model weights are included.
"@|Set-Content -LiteralPath (Join-Path $root 'BUILD-SOURCE.md') -Encoding utf8
    $inventory=@(Get-ChildItem -LiteralPath $root -File -Recurse | ForEach-Object {[pscustomobject]@{name=[IO.Path]::GetRelativePath($root,$_.FullName);bytes=$_.Length;sha256=(Get-FileHash -LiteralPath $_.FullName).Hash}})
    $inventory|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $root 'source-checksums.json') -Encoding utf8
    $archive=Join-Path $out 'NefKon-windows-corresponding-source-candidate.zip'
    Compress-Archive -LiteralPath $root -DestinationPath $archive -CompressionLevel Optimal
    Get-FileHash -LiteralPath $archive|Format-List
    Write-Host "Source files: $($inventory.Count), dependencies: $($deps.Count), flagged for license review: $($review.Count)"
}finally{
    Pop-Location
    $actual=(Resolve-Path -LiteralPath $stage).Path
    $tmp=[IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')+'\'
    if($actual.StartsWith($tmp,[StringComparison]::OrdinalIgnoreCase) -and (Split-Path $actual -Leaf) -match '^NefKon-source-kit-[0-9a-f]{32}$'){Remove-Item -LiteralPath $actual -Recurse}
}
