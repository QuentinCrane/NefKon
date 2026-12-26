#Requires -Version 7.2
param([Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
$root=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$json=cargo metadata --manifest-path (Join-Path $root 'Cargo.toml') --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc
if($LASTEXITCODE){throw 'Cargo metadata failed'}
$packages=($json|ConvertFrom-Json -AsHashtable).packages | Where-Object source | Sort-Object { $_.name }, { $_.version }
$licenses=[ordered]@{}
$out=[Text.StringBuilder]::new()
[void]$out.AppendLine("NefKon Preview | Third-party notices | Windows x64")
[void]$out.AppendLine("This inventory includes build dependencies. NefKon's own license is undecided.")
[void]$out.AppendLine("Sources: https://crates.io/crates/<name>/<version> and Cargo.lock in the matching source tree.")
[void]$out.AppendLine("The RAW decoder rawler is licensed under LGPL-2.1. See its full license below.")
[void]$out.AppendLine("This local preview has not been cleared for redistribution. Check source and relinking requirements before distribution.")
foreach($p in $packages){
 $dir=Split-Path $p.manifest_path
 [void]$out.AppendLine("$($p.name) $($p.version) | $($p.license) | $($p.repository)")
 $files=@(Get-ChildItem -LiteralPath $dir -File | Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE|COPYRIGHT)' })
 if($p.name -eq 'epaint_default_fonts'){$files+=@(Get-ChildItem -Path "$dir\fonts\*.txt")}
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
