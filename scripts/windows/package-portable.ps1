#Requires -Version 7.2
[CmdletBinding()]
param([string]$Destination=(Join-Path ([System.IO.Path]::GetTempPath()) ('NefKon-portable-'+[guid]::NewGuid().ToString('N'))),[string]$ExePath='', [string]$LabPath='')
$ErrorActionPreference='Stop'
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
if(Test-Path -LiteralPath $Destination){throw 'Use a new destination. Never overwrite an existing package.'}
$dest=New-Item -ItemType Directory -Path $Destination
foreach($name in @('nefkon.exe','nefkon-lab.exe')){
 $src=if($name-eq'nefkon.exe'-and$ExePath){$ExePath}elseif($name-eq'nefkon-lab.exe'-and$LabPath){$LabPath}else{Join-Path $repo ('target\release\'+$name)}
 if(!(Test-Path -LiteralPath $src)){throw 'Build the release workspace first.'}
 Copy-Item -LiteralPath $src -Destination (Join-Path $dest $name)
}
Copy-Item -LiteralPath (Join-Path $repo 'README.md') -Destination (Join-Path $dest 'README.md')
Copy-Item -LiteralPath (Join-Path $repo 'README.en.md') -Destination (Join-Path $dest 'README.en.md')
$docs=Join-Path $repo 'docs'
foreach($file in Get-ChildItem -LiteralPath $docs -Recurse -File){
 if($file.Extension -notin '.md','.csv','.png'){continue}
 $relative=[IO.Path]::GetRelativePath($repo,$file.FullName)
 $target=Join-Path $dest $relative
 [void][IO.Directory]::CreateDirectory((Split-Path $target -Parent))
 Copy-Item -LiteralPath $file.FullName -Destination $target
}
# Keep bundled docs navigable while pointing source-only links at GitHub.
$web='https://github.com/QuentinCrane/NefKon'
foreach($page in Get-ChildItem -LiteralPath $dest -Recurse -File -Filter '*.md'){
 $body=Get-Content -LiteralPath $page.FullName -Raw
 $body=$body -replace '\]\((?:\.\./)*(Cargo\.lock|Cargo\.toml)\)', ("]($web/blob/main/" + '$1)')
 $body=$body -replace '\]\((?:\.\./)*(scripts|crates|apps|assets|packaging|artifacts)/', ("]($web/tree/main/" + '$1/')
 Set-Content -LiteralPath $page.FullName -Value $body -NoNewline -Encoding utf8
}
Get-Content -Raw -Encoding utf8 -LiteralPath (Join-Path $repo 'packaging\windows\QuickStart.txt') | Set-Content -Encoding utf8BOM -LiteralPath (Join-Path $dest 'QuickStart.txt')
& "$PSScriptRoot\..\common\collect-notices.ps1" -Output (Join-Path $dest 'ThirdPartyNotices.txt')
Get-ChildItem -LiteralPath $dest -File -Recurse | ForEach-Object {
 [pscustomobject]@{name=$_.FullName.Substring($dest.FullName.Length+1); bytes=$_.Length; sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash}
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $dest 'checksums.json') -Encoding utf8
Write-Output $dest.FullName
