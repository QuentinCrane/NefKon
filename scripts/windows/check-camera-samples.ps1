#Requires -Version 7.2
[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$Source,
 [switch]$Render,
 [switch]$EstimateCamera,
 [string]$LabPath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon-lab.exe'),
 [string]$Output=(Join-Path ([IO.Path]::GetTempPath()) ('NefKon-cameras-'+[guid]::NewGuid().ToString('N')+'.csv'))
)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$false
$lab=(Resolve-Path -LiteralPath $LabPath).Path
$root=(Resolve-Path -LiteralPath $Source).Path
if(!(Test-Path -LiteralPath $root -PathType Container)){throw 'Use a directory containing camera originals.'}
if(![IO.Path]::GetExtension($Output).Equals('.csv',[StringComparison]::OrdinalIgnoreCase) -or (Test-Path -LiteralPath $Output)){throw 'Choose a new CSV path.'}
$inputs=@(Get-ChildItem -LiteralPath $root -File -Recurse | Where-Object Extension -In '.nef','.nrw' | Sort-Object FullName)
if(!$inputs.Count){throw 'No NEF/NRW inputs.'}
$icc=Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm'
if($Render){
 if(!(Test-Path -LiteralPath $icc)){throw 'Missing sRGB profile'}
 $renderRoot=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-render-'+[guid]::NewGuid().ToString('N')))
 Write-Output "RGB16 test outputs: $renderRoot"
}
function Test-CameraRendering([string]$Path,$Row){
 $run=New-Item -ItemType Directory -Path (Join-Path $renderRoot ($Row.sha256+"-"+[guid]::NewGuid().ToString("N")))
 $zero=Join-Path $run 'zero.tif'
 $repeat=Join-Path $run 'repeat.tif'
 $plus=Join-Path $run 'plus.tif'
 foreach($item in $zero,$repeat,$plus){
  $ev=if($item -eq $plus){'1'}else{'0'}
  $rendered=(& $lab render $Path $ev $item $icc 2>&1|Out-String)
  if($LASTEXITCODE -ne 0 -or $rendered -notmatch '(?m)^output=(\d+x\d+)'){throw "Failed to render $ev EV"}
  $size=$Matches[1]
  if($Row.rgb16 -and $Row.rgb16 -ne $size){throw 'Output dimensions changed'}
  $Row.rgb16=$size
  $header=(& $lab inspect $item 2>&1|Out-String)
  if($LASTEXITCODE -ne 0 -or $header -notmatch "^RGB16 $size orientation=NoTransforms compression=\d+ ICC=[1-9]"){throw 'Invalid RGB16 TIFF, orientation or profile'}
 }
 $same=(& $lab compare $zero $repeat 2>&1|Out-String)
 if($LASTEXITCODE -ne 0 -or $same -notmatch 'changed_pixels: 0,'){throw 'Repeat differs'}
 $changed=(& $lab compare $zero $plus 2>&1|Out-String)
 if($LASTEXITCODE -ne 1 -or $changed -notmatch 'icc_equal_and_present=true .*changed_pixels: ([1-9]\d*)'){throw 'Expected exposure to affect RGB16 pixels'}
 $Row.changedPlusOne=$Matches[1]
 $Row.status='rendered'
}
$records=foreach($file in $inputs){
 $row=[ordered]@{sha256='';format=$file.Extension.ToLowerInvariant();camera='';bits='';compression='';sensor='';embedded='';rgb16='';changedPlusOne='';status='failed';detail=''}
 try{
  if($EstimateCamera){
   foreach($field in 'estimatedTone','estimatedGeometry','cornerEV','matched','heldOut','before','after'){$row[$field]=''}
  }
  $row.sha256=(Get-FileHash -LiteralPath $file.FullName).Hash
  $probe=(& $lab probe $file.FullName 2>&1 | Out-String)
  $code=$LASTEXITCODE
  if($probe -match 'raw_bits=(\d+) tiff_compression=(\d+)'){$row.bits=$Matches[1];$row.compression=$Matches[2]}
  if($probe -match '(?m)^sensor=(.+?) (\d+x\d+) cpp='){
   $row.camera=$Matches[1] -replace '^[\s=+@-]+',''
   $row.sensor=$Matches[2]
  }
  if($probe -match '(?m)^embedded=(\d+x\d+)'){$row.embedded=$Matches[1]}
  if((Get-FileHash -LiteralPath $file.FullName).Hash -ne $row.sha256){throw 'Source changed while probing'}
  if($code -ne 0 -and $probe -match 'NEF compression Some\(([a-zA-Z0-9]+)\) is not supported'){throw "Unsupported compression: $($Matches[1])"}
  if($code -ne 0 -or !$row.bits -or !$row.sensor -or !$row.embedded){throw "Incomplete sensor or embedded preview probe (exit $code)"}
  $row.status='decoded'
  if($Render){Test-CameraRendering $file.FullName $row}
  if($EstimateCamera){
    $fit=(& $lab estimate-camera $file.FullName 2>&1|Out-String)
    # CameraFit may include optional settings after corner_ev. Parse the
    # measurement separately so additions do not invalidate older samples.
    if($LASTEXITCODE -ne 0 -or $fit -notmatch 'tone: (true|false), geometry: (true|false)'){throw 'Camera estimate unavailable'}
    $row.estimatedTone=$Matches[1]
    $row.estimatedGeometry=$Matches[2]
    if($fit -notmatch '\bcorner_ev: (-?\d+(?:\.\d+)?)(?=,| \})'){throw 'Missing corner correction'}
    $row.cornerEV=$Matches[1]
    if($fit -notmatch '\bmatched: (\d+), held_out: (\d+), before: (\d+(?:\.\d+)?), after: (\d+(?:\.\d+)?) \}\s*$'){throw 'Incomplete measurement'}
    $row.matched=$Matches[1]
    $row.heldOut=$Matches[2]
    $row.before=$Matches[3]
    $row.after=$Matches[4]
    if([int]$row.heldOut -le 0){throw 'Missing validation samples'}
    if($row.estimatedTone -eq 'true' -and [double]$row.after -ge [double]$row.before){throw 'No improvement for tone estimate'}
  }
 }catch{
  $row.status='failed'
  $row.detail="Check failed: $($_.Exception.Message)"
 }finally{
  if($row.sha256 -and (Get-FileHash -LiteralPath $file.FullName).Hash -ne $row.sha256){throw 'Source changed while testing'}
 }
 [pscustomobject]$row
}
$records|Export-Csv -LiteralPath $Output -Encoding utf8BOM -NoClobber
$records|Group-Object camera,format,bits,compression,sensor,status|Select-Object Count,Name|Format-Table -AutoSize
Write-Output "Local coverage: $Output"
if($records.status -contains 'failed'){throw 'Some samples failed. See the CSV.'}
