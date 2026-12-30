#Requires -Version 7.2
param([Parameter(Mandatory)][string]$Output,[switch]$Android)
$ErrorActionPreference='Stop'
$root=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$platform=if($Android){'aarch64-linux-android'}else{'x86_64-pc-windows-msvc'}
$json=cargo metadata --manifest-path (Join-Path $root 'Cargo.toml') --format-version 1 --locked --filter-platform $platform
if($LASTEXITCODE){throw 'Cargo metadata failed'}
$metadata=$json|ConvertFrom-Json -AsHashtable
$packages=$metadata.packages | Where-Object { $_.source -or $_.name -eq "rawler" } | Sort-Object { $_.name }, { $_.version }
if($Android){
 $nodes=@{}
 foreach($node in $metadata.resolve.nodes){$nodes[$node.id]=$node.dependencies}
 $seen=@{}
 function Add-NefKonDependency([string]$Id){
  if($seen[$Id]){return}
  $seen[$Id]=$true
  foreach($dep in $nodes[$Id]){Add-NefKonDependency $dep}
 }
 Add-NefKonDependency ($metadata.packages | Where-Object name -eq 'nefkon-android').id
 $packages=$packages | Where-Object {$seen[$_.id]}
}
$licenses=[ordered]@{}
$out=[Text.StringBuilder]::new()
if($Android){
 [void]$out.AppendLine("NefKon Android | Rust third-party notices")
}else{
 [void]$out.AppendLine("NefKon Preview | Third-party notices | Windows x64")
}
[void]$out.AppendLine("This inventory includes build dependencies. NefKon's own license is undecided.")
[void]$out.AppendLine("Sources: https://crates.io/crates/<name>/<version> and Cargo.lock in the matching source tree.")
[void]$out.AppendLine("The RAW decoder rawler is licensed under LGPL-2.1. See its full license below.")
if(!$Android){
 [void]$out.AppendLine("This local preview has not been cleared for redistribution. Check source and relinking requirements before distribution.")
 [void]$out.AppendLine("Embedded epaint_default_fonts assets have separate notices: Hack, Noto Emoji (OFL), Ubuntu Light (UFL), and emoji-icon-font (MIT). Full bundled license texts below.")
}
foreach($p in $packages){
 $dir=Split-Path $p.manifest_path
 [void]$out.AppendLine("$($p.name) $($p.version) | $($p.license) | $($p.repository)")
 $files=@(Get-ChildItem -LiteralPath $dir -File | Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE|COPYRIGHT)' })
 if($p.name -eq 'epaint_default_fonts'){
  $fontFiles=@(Get-ChildItem -Path "$dir\fonts\*.txt")
  $required=@('Hack-Regular.txt','OFL.txt','UFL.txt','emoji-icon-font-mit-license.txt')
  foreach($name in $required){if($name-notin$fontFiles.Name){throw "Missing embedded font notice $name"}}
  $files+=$fontFiles
 }
 foreach($f in $files){
  $hash=(Get-FileHash -LiteralPath $f.FullName).Hash
  if(!$licenses.Contains($hash)){$licenses[$hash]=@{names=@();text=[IO.File]::ReadAllText($f.FullName)}}
  $licenses[$hash].names+="$($p.name) $($p.version) / $($f.Name)"
 }
}
foreach($item in $licenses.Values){
 [void]$out.AppendLine()
 [void]$out.AppendLine(('='*72))
 [void]$out.AppendLine(($item.names -join ', '))
 [void]$out.AppendLine($item.text)
}
if($out.ToString() -notmatch 'GNU LESSER GENERAL PUBLIC LICENSE'){throw 'Missing rawler license'}
[IO.File]::WriteAllText($Output,$out.ToString(),[Text.UTF8Encoding]::new($true))
Write-Host "Inventory: $($packages.Count) Cargo packages and $($licenses.Count) distinct bundled notices."
