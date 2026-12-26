#Requires -Version 7.2
[CmdletBinding()]
param([string]$MakeNSIS='makensis.exe',[string]$OutputDirectory=(Join-Path $PSScriptRoot '..\..\artifacts\windows\local'))
$ErrorActionPreference='Stop'
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$compiler=(Get-Command $MakeNSIS -CommandType Application).Source
$nsis=Split-Path $compiler
if(!(Test-Path "$nsis\Include\MUI2.nsh")){$nsis=Split-Path $nsis}
$dir=New-Item -ItemType Directory -Force -Path $OutputDirectory
$work=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ("NefKon-setup-"+[guid]::NewGuid().ToString('N')))
Push-Location $repo
try{
 $version=([regex]::Match((Get-Content Cargo.toml -Raw),'(?m)^version = "(\d+\.\d+\.\d+)-preview\.(\d+)"')).Groups
 if(!$version[1].Success){throw 'Only preview builds are supported. Formal builds require the full parity gate.'}
 $numeric=$version[1].Value+'.'+$version[2].Value
 $tag=$version[1].Value+'-preview.'+$version[2].Value
 $base="NefKon-$tag-windows-x64"
 $setup=Join-Path $dir.FullName "$base-setup.exe"
 $zip=Join-Path $dir.FullName "$base-portable.zip"
 $checks=Join-Path $dir.FullName "$base-SHA256SUMS.txt"
 foreach($f in $setup,$zip,$checks){if(Test-Path -LiteralPath $f){throw "Choose a new output directory. Already exists: $f"}}
 cargo build --workspace --release --locked
 if($LASTEXITCODE){throw 'Build failed'}
 $exe=Get-Item -LiteralPath 'target\release\nefkon.exe'
 if($exe.VersionInfo.ProductVersion -ne $tag){throw 'Version resource mismatch'}
 foreach($binary in 'nefkon.exe','nefkon-lab.exe'){
  $pe=[IO.BinaryReader]::new([IO.File]::OpenRead((Join-Path $exe.DirectoryName $binary)))
  try{
   $pe.BaseStream.Position=60
   $pe.BaseStream.Position=$pe.ReadUInt32()
   if($pe.ReadUInt32() -ne 0x4550 -or $pe.ReadUInt16() -ne 0x8664){throw "Need x64 PE binary: $binary"}
  }finally{$pe.Dispose()}
 }
 $payload=Join-Path $work.FullName 'NefKon'
 & "$PSScriptRoot\package-portable.ps1" -Destination $payload
 $stagedZip=Join-Path $work "$base-portable.zip"
 $stagedSetup=Join-Path $work "$base-setup.exe"
 Compress-Archive -LiteralPath $payload -DestinationPath $stagedZip -CompressionLevel Optimal
 & "$PSScriptRoot\check-portable.ps1" -Archive $stagedZip -CompareBuild $exe.DirectoryName
 $installerPayload=New-Item -ItemType Directory -Path (Join-Path $work.FullName 'setup')
 foreach($name in 'nefkon.exe','ThirdPartyNotices.txt'){
  Copy-Item -LiteralPath (Join-Path $payload $name) -Destination $installerPayload
 }
 Get-Content "$nsis\COPYING" -Raw | Add-Content -LiteralPath "$installerPayload\ThirdPartyNotices.txt" -Encoding utf8
 $size=[math]::Ceiling(((Get-ChildItem -LiteralPath $installerPayload -File|Measure-Object Length -Sum).Sum)/1024)
 $engine=Join-Path $work 'install.exe'
 & $compiler /V2 /INPUTCHARSET UTF8 "/DOUTFILE=$engine" "/DPAYLOAD=$installerPayload" "/DVERSION=$tag" "/DNUMERIC=$numeric" "/DKIB=$size" "$repo\packaging\windows\setup.nsi"
 if($LASTEXITCODE -or !(Test-Path -LiteralPath $engine)){throw 'NSIS compile failed'}
 & "$PSScriptRoot\build-setup-ui.ps1" -Engine $engine -Destination $stagedSetup -Tag $tag -Numeric $numeric -KiB $size
 if((Get-Item -LiteralPath $stagedSetup).VersionInfo.ProductVersion -ne $tag){throw 'Installer version mismatch'}
 [IO.File]::Copy($stagedSetup,$setup)
 [IO.File]::Copy($stagedZip,$zip)
 Get-FileHash -LiteralPath $setup,$zip -Algorithm SHA256 | ForEach-Object { $_.Hash.ToLowerInvariant()+'  '+[IO.Path]::GetFileName($_.Path) } | Set-Content -LiteralPath $checks -Encoding ascii
 Get-Content -LiteralPath $checks
}finally{Pop-Location}
