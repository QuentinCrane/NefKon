#Requires -Version 7.2
[CmdletBinding()]
param([string]$Destination=(Join-Path ([System.IO.Path]::GetTempPath()) ('NefKon-portable-'+[guid]::NewGuid().ToString('N'))),[string]$ExePath='', [string]$LabPath='')
$ErrorActionPreference='Stop'
$repo=Split-Path $PSScriptRoot -Parent
if(Test-Path -LiteralPath $Destination){throw 'Use a new destination. Never overwrite an existing package.'}
$dest=New-Item -ItemType Directory -Path $Destination
foreach($name in @('nefkon.exe','nefkon-lab.exe')){
 $src=if($name-eq'nefkon.exe'-and$ExePath){$ExePath}elseif($name-eq'nefkon-lab.exe'-and$LabPath){$LabPath}else{Join-Path $repo ('target\release\'+$name)}
 if(!(Test-Path -LiteralPath $src)){throw 'Build the release workspace first.'}
 Copy-Item -LiteralPath $src -Destination (Join-Path $dest $name)
}
Copy-Item -LiteralPath (Join-Path $repo 'README.md') -Destination (Join-Path $dest 'README.md')
Copy-Item -LiteralPath (Join-Path $repo 'README.en.md') -Destination (Join-Path $dest 'README.en.md')
$docs=New-Item -ItemType Directory -Path (Join-Path $dest 'docs')
foreach($name in @('PLAN.md','STATUS.md','PARITY.md','PARITY_MATRIX.csv','WORKSPACES.md','STUDIO_DESIGN.md','EDITOR.md','EDITOR_COMPONENTS.md','ENGINE_PROVIDER.md','INDEPENDENT_WORKFLOWS.md','OPEN_SOURCE.md','GUIDE.md','PRINTING.md','DEVELOPMENT.md','WINDOWS.md','PREVIEW.md','PRESS.md','CAMERAS.md','CAMERA_FIT.md','XMP.md','EXPOSURE_SYNC.md')){
 $source=Join-Path $repo ('docs\'+$name)
 Copy-Item -LiteralPath $source -Destination (Join-Path $docs $name)
}
$media=New-Item -ItemType Directory -Path (Join-Path $docs 'media')
foreach($name in 'cover.png','workspace.png','compare.png'){
 $source=Join-Path $repo ('docs\media\'+$name)
 Copy-Item -LiteralPath $source -Destination $media
}
# Keep bundled docs navigable while pointing source-only links at GitHub.
$web='https://github.com/QuentinCrane/NefKon'
foreach($page in Get-ChildItem -LiteralPath $dest -Recurse -File -Filter '*.md'){
 $body=Get-Content -LiteralPath $page.FullName -Raw
 $body=$body.Replace('](scripts/',"]($web/blob/main/scripts/").Replace('](../scripts/',"]($web/blob/main/scripts/")
 $body=$body.Replace('](../crates/',"]($web/tree/main/crates/").Replace('](../packaging/',"]($web/tree/main/packaging/")
 Set-Content -LiteralPath $page.FullName -Value $body -NoNewline -Encoding utf8
}
Get-Content -Raw -Encoding utf8 -LiteralPath (Join-Path $repo 'packaging\windows\QuickStart.txt') | Set-Content -Encoding utf8BOM -LiteralPath (Join-Path $dest 'QuickStart.txt')
& "$PSScriptRoot\collect-notices.ps1" -Output (Join-Path $dest 'ThirdPartyNotices.txt')
Get-ChildItem -LiteralPath $dest -File -Recurse | ForEach-Object {
 [pscustomobject]@{name=$_.FullName.Substring($dest.FullName.Length+1); bytes=$_.Length; sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash}
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $dest 'checksums.json') -Encoding utf8
Write-Output $dest.FullName
