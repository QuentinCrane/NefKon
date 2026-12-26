[CmdletBinding()]
param([Parameter(Mandatory)][string]$SidecarDirectory,
 [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
 [string]$Source=(Join-Path $PSScriptRoot '..\..\samples'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-review-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
function Open-ReviewWindow{
 Invoke-Control '编辑(E)'
 Invoke-Control '核对尼康旁文件…'
 Wait-ForControl '采用评级'
}
foreach($n in 'DSC_4345.NEF','DSC_4301.NEF'){
 $photos=New-Item -ItemType Directory (Join-Path $run ($n+'-review'))
 $side=New-Item -ItemType Directory (Join-Path $photos 'NKSC_PARAM')
 $edits=New-Item -ItemType Directory (Join-Path $photos 'NefKon Edits')
 $raw=Join-Path $photos $n
 $record=Join-Path $side ($n+'.nksc')
 $inputRecord=Join-Path $SidecarDirectory ($n+'.nksc')
 $recipe=Join-Path $edits ($n+'.toml')
 Copy-Item -LiteralPath (Join-Path $Source $n) -Destination $raw
 Copy-Item -LiteralPath $inputRecord -Destination $record
 @('version = 2','[edits]','rating = 5','label = 9','ev = 0.25','saturation = 0.5')|Set-Content -LiteralPath $recipe -Encoding ascii
 $initial=(Get-FileHash -LiteralPath $recipe).Hash
 $hash=(Get-FileHash -LiteralPath $record).Hash
 try{
  Start-Trial
  if($n -eq 'DSC_4345.NEF'){Invoke-Control '独立保存，手动同步'}
  Open-ReviewWindow
  if($n -eq 'DSC_4345.NEF'){
   Invoke-Control '采用评级'
   Invoke-Control '取消核对'
   if((Get-FileHash $recipe).Hash -ne $initial){throw 'Cancel changed recipe'}
   Open-ReviewWindow
   Invoke-Control '采用评级'
   # Only change the disposable sidecar, never the reference.
   [IO.File]::AppendAllText($record,"<!-- another editor -->")
   Invoke-Control '保存所选到独立配方'
   Wait-ForControl '尼康记录已变化*'
   if((Get-FileHash $recipe).Hash -ne $initial){throw 'Stale review overwrote recipe'}
   Copy-Item -LiteralPath $inputRecord -Destination $record -Force
   Invoke-Control '重新核对'
   Invoke-Control '采用评级'
   Invoke-Control '保存所选到独立配方'
   $saved=Get-Content $recipe -Raw
   if($saved -notmatch 'rating = 3' -or $saved -notmatch 'label = 9' -or $saved -notmatch 'ev = 0.25'){throw 'Selective rating failed'}
   Open-ReviewWindow
   Invoke-Control '采用标签'
   Invoke-Control '保存所选到独立配方'
   if((Get-Content $recipe -Raw) -notmatch 'label = 1\s'){throw 'Label failed'}
   Write-Result 'PASS cancel, stale sidecar refusal, selective three-star import, red label separately.'
  }else{
   Invoke-Control '采用曝光'
   Invoke-Control '保存所选到独立配方'
   $saved=Get-Content $recipe -Raw
   if($saved -notmatch 'ev = 1.0' -or $saved -notmatch 'rating = 5' -or $saved -notmatch 'saturation = 0.5'){throw 'Exposure merge changed other fields'}
   Write-Result 'PASS exposure import, local rating and saturation retained.'
  }
  Close-Trial
  if((Get-FileHash $record).Hash -ne $hash -or (Get-FileHash $inputRecord).Hash -ne $hash){throw 'Sidecar mismatch'}
  if((Get-FileHash $raw).Hash -ne (Get-FileHash (Join-Path $Source $n)).Hash){throw 'Photo mismatch'}
  Write-Result "PASS $n and original sidecar hashes unchanged."
 }finally{Close-Trial;Write-Host "Evidence: $run"}
}
