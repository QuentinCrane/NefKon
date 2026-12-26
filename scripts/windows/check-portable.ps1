#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Archive,[string]$CompareBuild)
$ErrorActionPreference='Stop'
$zip=Get-Item -LiteralPath $Archive
$dest=Join-Path ([IO.Path]::GetTempPath()) ('NefKon-verify-'+[guid]::NewGuid().ToString('N'))
Expand-Archive -LiteralPath $zip.FullName -DestinationPath $dest
$root=Join-Path $dest 'NefKon'
$manifest=Join-Path $root 'checksums.json'
$records=Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
$index=@{}
foreach($entry in $records){
 if(!$entry.name -or $index.ContainsKey($entry.name)){throw "Invalid or repeated name: $($entry.name)"}
 $index[$entry.name]=$entry
}
foreach($name in 'nefkon.exe','nefkon-lab.exe','QuickStart.txt','README.md','ThirdPartyNotices.txt','docs\media\cover.png','docs\media\compare.png','docs\media\workspace.png','docs\media\android.png','docs\media\phone.png'){
 if(!$index.ContainsKey($name)){throw "Missing required file: $name"}
}
$links=0
foreach($file in Get-ChildItem -LiteralPath $dest -Recurse -File -Force){
 if($file.FullName -eq $manifest){continue}
 $name=[IO.Path]::GetRelativePath($root,$file.FullName)
 if(!$index.ContainsKey($name)){throw "Unlisted file: $name"}
 $entry=$index[$name]
 $hash=(Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
 if($file.Length -ne $entry.bytes -or $hash -ne $entry.sha256){throw "Corrupt file: $name"}
 $index.Remove($name)
 if($CompareBuild -and $name -in 'nefkon.exe','nefkon-lab.exe'){
    if((Get-FileHash -LiteralPath (Join-Path $CompareBuild $name)).Hash -ne $hash){throw "Different executable: $name"}
 }
 if($file.Extension -ne '.md'){continue}
 $body=Get-Content -LiteralPath $file.FullName -Raw
 foreach($m in [regex]::Matches($body,'\]\(([^\)]+)\)')){
    $url=$m.Groups[1].Value.Split('#')[0]
    if(!$url -or $url -match '://'){continue}
    $target=[IO.Path]::GetFullPath($url,$file.DirectoryName)
    if(!$target.StartsWith($root+'\',[StringComparison]::OrdinalIgnoreCase) -or !(Test-Path -LiteralPath $target)){
        throw "Broken local link in $name -> $url"
    }
    $links++
 }
}
if($index.Count){throw "Missing files: $($index.Keys -join ', ')"}
"PASS $($records.Count) files, $links local document links. Verified copy: $root"
