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
$docs=New-Item -ItemType Directory -Path (Join-Path $dest 'docs')
foreach($name in @('PLAN.md','STATUS.md','PARITY.md','PARITY_MATRIX.csv','WORKSPACES.md','STUDIO_DESIGN.md','EDITOR.md','EDITOR_COMPONENTS.md','ENGINE_PROVIDER.md','INDEPENDENT_WORKFLOWS.md','OPEN_SOURCE.md')){
 Copy-Item -LiteralPath (Join-Path $repo ('docs\'+$name)) -Destination (Join-Path $docs $name)
}
@(
 'NefKon independent local trial. Not a formal NX Studio replacement.',
 'Run nefkon.exe. No Nikon SDK, login or external server is required.',
 'Use --settings-dir "<new independent directory>" to isolate preferences.',
 'Original RAW files stay unchanged. Do not distribute this development package:',
 'third-party notice aggregation and formal parity acceptance remain pending.'
) | Set-Content -LiteralPath (Join-Path $dest 'TRIAL.txt') -Encoding utf8
Get-ChildItem -LiteralPath $dest -File -Recurse | ForEach-Object {
 [pscustomobject]@{name=$_.FullName.Substring($dest.FullName.Length+1); bytes=$_.Length; sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash}
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $dest 'checksums.json') -Encoding utf8
Write-Output $dest.FullName
