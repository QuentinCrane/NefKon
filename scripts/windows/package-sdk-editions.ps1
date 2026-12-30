#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BuildDirectory,
    [Parameter(Mandatory)][string]$OutputRoot,
    [Parameter(Mandatory)][string]$MakeNSIS,
    [Parameter(Mandatory)][string]$PrivateManifest,[Parameter(Mandatory)][string]$EvidenceDirectory,
    [string]$BuildId='r24'
)
$ErrorActionPreference='Stop'
if($BuildId -notmatch '^[a-z0-9-]+$'){throw 'Invalid build ID'}
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$build=(Resolve-Path -LiteralPath $BuildDirectory).Path
$compiler=(Resolve-Path -LiteralPath $MakeNSIS).Path
$private=(Resolve-Path -LiteralPath $PrivateManifest).Path
$tag=(Get-Content -LiteralPath (Join-Path $repo 'packaging/windows/VERSION') -Raw).Trim()
if($tag -notmatch '^\d+\.\d+\.\d+$'){throw 'Invalid app version'}
if(Test-Path -LiteralPath $OutputRoot){throw 'Choose a new package output root'}
$out=(New-Item -Type Directory $OutputRoot).FullName
$evidence=(New-Item -Type Directory -Force $EvidenceDirectory).FullName
$stage=(New-Item -Type Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-editions-stage-'+[guid]::NewGuid().ToString('N')))).FullName
$previousOffline=$env:CARGO_NET_OFFLINE;$env:CARGO_NET_OFFLINE='true'
Push-Location $repo
try{
    $exe=Join-Path $build 'nefkon.exe';$lab=Join-Path $build 'nefkon-lab.exe'
    $provenancePath=Join-Path $build 'build-provenance.json'
    if(!(Test-Path -LiteralPath $provenancePath)){throw 'Build provenance missing; run build-edition-binaries.ps1'}
    $p=Get-Content -LiteralPath $provenancePath -Raw|ConvertFrom-Json
    if($p.schema-ne1 -or $p.revision-ne(git rev-parse HEAD).Trim() -or $p.app_sha256-ne(Get-FileHash $exe).Hash -or $p.lab_sha256-ne(Get-FileHash $lab).Hash){throw 'Binaries do not match current committed build provenance'}
    foreach($record in $p.inputs){
        $file=Join-Path $repo $record.name
        if(!(Test-Path -LiteralPath $file -PathType Leaf) -or (Get-FileHash -LiteralPath $file).Hash-ne$record.sha256){throw "Build inputs changed: $($record.name)"}
    }

    if((Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $tag){throw 'App version resource mismatch'}
    & $lab provider-check $private
    if($LASTEXITCODE){throw 'Private manifest must point to a current validated user-owned adapter'}
    $notices=Join-Path $stage 'ThirdPartyNotices.txt'
    & "$PSScriptRoot\..\common\collect-notices.ps1" -Output $notices
    $nsisRoot=Split-Path $compiler -Parent
    if(!(Test-Path -LiteralPath "$nsisRoot\COPYING")){$nsisRoot=Split-Path $nsisRoot}
    Get-Content "$nsisRoot\COPYING" -Raw | Add-Content -LiteralPath $notices -Encoding utf8
    $publicFiles=@('nefkon.exe','nefkon-lab.exe','LOCAL_PROVIDER.md','Build-Local-Provider.ps1','ThirdPartyNotices.txt','RELEASE-READINESS.md')
    foreach($edition in 'public','private'){
        $dir=New-Item -Type Directory (Join-Path $out $edition)
        $payload=New-Item -Type Directory (Join-Path $stage $edition)
        Copy-Item -LiteralPath $exe,$lab -Destination $payload
        Copy-Item -LiteralPath (Join-Path $repo 'docs/CONNECT_LOCAL_PROVIDER.md') -Destination (Join-Path $payload 'LOCAL_PROVIDER.md')
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'Build-Local-Provider.ps1') -Destination $payload
        Copy-Item -LiteralPath $notices -Destination $payload
        @'
NefKon Windows SDK-free application, redistribution candidate.
This package does not include Nikon SDK files or the private bridge.
The local provider connection is independently selected by the user.
The existing workspace uses LGPL-2.1 rawler. Before distribution, satisfy
its corresponding-source/relinking and license notice obligations and
confirm the application's own license and other dependency obligations.
The source/rebuild kit and license inventory are separate from this installer.
No claim is made that this package has completed legal review.
'@ | Set-Content -LiteralPath (Join-Path $payload 'RELEASE-READINESS.md') -Encoding utf8
        $label="Public, SDK-free candidate"
        if($edition -eq 'private'){
            $label="Private, local SDK configured"
            Copy-Item -LiteralPath $private -Destination (Join-Path $payload 'nefkon-private-provider.toml')
            @'
PRIVATE LOCAL INSTALLATION ONLY.
This edition includes a configuration pointing to the owner's existing
authorized local SDK and adapter; it does not embed or redeliver the SDK files.
It will work on this computer while the validated files remain available.
Do not upload or share this manifest, this installer, or this ZIP.
'@ | Add-Content -LiteralPath (Join-Path $payload 'RELEASE-READINESS.md') -Encoding utf8
        }
        $marker="edition-$edition.txt"
        $label | Set-Content -LiteralPath (Join-Path $payload $marker) -Encoding ascii
        $expected=@($publicFiles)+$marker
        if($edition -eq 'private'){$expected+='nefkon-private-provider.toml'}
        $actual=@(Get-ChildItem -LiteralPath $payload -File).Name
        if(Compare-Object ($expected|Sort-Object) ($actual|Sort-Object)){throw "Unexpected payload files $edition"}
        $records=@(Get-ChildItem -LiteralPath $payload -File | Sort-Object Name | ForEach-Object {
            [pscustomobject]@{name=$_.Name;bytes=$_.Length;sha256=(Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant()}
        })
        $records | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $payload 'checksums.json') -Encoding utf8
        $name="NefKon-$tag-$BuildId-$edition-windows-x64"
        $zip=Join-Path $dir "$name-portable.zip"
        $setup=Join-Path $dir "$name-setup.exe"
        Compress-Archive -Path (Join-Path $payload.FullName '*') -DestinationPath $zip -CompressionLevel Optimal
        $opts=@('/V4','/INPUTCHARSET','UTF8',"/DOUTFILE=$setup","/DPAYLOAD=$($payload.FullName)","/DVERSION=$tag","/DNUMERIC=$tag.0","/DEDITION=$edition","/DEDITION_TITLE=$label")
        if($edition -eq 'private'){$opts+='/DPRIVATE_PROVIDER'}
        & $compiler @opts (Join-Path $repo 'packaging/windows/setup-editions.nsi') *> (Join-Path $evidence "$edition-installer-build.log")
        if($LASTEXITCODE -or !(Test-Path -LiteralPath $setup)){throw "NSIS failed for $edition. See $evidence\$edition-installer-build.log"}
        Get-FileHash -LiteralPath $setup,$zip | ForEach-Object {$_.Hash.ToLowerInvariant()+'  '+[IO.Path]::GetFileName($_.Path)} | Set-Content -LiteralPath (Join-Path $dir 'SHA256SUMS.txt') -Encoding ascii
    }
}finally{
    Pop-Location
    $env:CARGO_NET_OFFLINE=$previousOffline
    $actual=(Resolve-Path -LiteralPath $stage).Path
    $root=[IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')+'\'
    if($actual.StartsWith($root,[StringComparison]::OrdinalIgnoreCase) -and (Split-Path $actual -Leaf) -match '^NefKon-editions-stage-[0-9a-f]{32}$'){
        Remove-Item -LiteralPath $actual -Recurse
    }
}
Write-Host "Two editions built locally: $out"
