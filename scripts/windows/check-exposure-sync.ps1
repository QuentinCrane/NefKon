[CmdletBinding()]
param([Parameter(Mandatory)][string]$Source,
 [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
 [string]$ReturnedSidecar)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$lab=Join-Path (Split-Path $exe) 'nefkon-lab.exe'
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-sync-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$photo='DSC_4301.NEF'
$raw=Join-Path $run $photo
$record=Join-Path (New-Item -ItemType Directory (Join-Path $run 'NKSC_PARAM')) "$photo.nksc"
$recipe=Join-Path (New-Item -ItemType Directory (Join-Path $run 'NefKon Edits')) "$photo.toml"
$original=Join-Path $Source "NKSC_PARAM\$photo.nksc"
$before=(Get-FileHash -LiteralPath $original).Hash
Copy-Item -LiteralPath (Join-Path $Source $photo) -Destination $raw
Copy-Item -LiteralPath $original -Destination $record
$nef=(Get-FileHash $raw).Hash
$mode=Join-Path $settings 'ExposureSync\mode'
function Set-TestRecipe([string]$Ev){
 @('version = 2','[edits]','rating = 4','label = 9',('ev = '+$Ev),'saturation = 0.5') | Set-Content -LiteralPath $recipe -Encoding ascii
}
function Open-TestReview{
 Invoke-Control '编辑(E)'
 Invoke-Control '核对尼康旁文件…'
 Wait-ForControl '确认关联当前照片 · 仅曝光'
}
function Assert-TestExposure([string]$Local,[string]$Remote){
 $text=Get-Content -LiteralPath $recipe -Raw
 if($text -notmatch ("(?m)^ev = "+[regex]::Escape($Local)+"\s*$") -or $text -notmatch 'rating = 4' -or $text -notmatch 'label = 9' -or $text -notmatch 'saturation = 0.5'){throw "Unexpected local edits: $($text.Substring(0,[math]::Min(180,$text.Length)))"}
 $fields=& $lab sidecar $record
 if($LASTEXITCODE -ne 0 -or !$fields.Contains("exposure_ev: Some($Remote)")){throw "Unexpected remote: $fields"}
}
function Start-SyncTest {
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*'
}
function Set-TestEV([double]$Value){
 $e=Find-Control 'EV'
 $e.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue($Value)
 Start-Sleep -Milliseconds 1400
}
Set-TestRecipe '0.5'
try{
 Start-SyncTest
 Invoke-Control '暂不选择'
 if((Test-Path $mode) -or (Get-FileHash $record).Hash -ne $before){throw 'Cancel changed settings or record'}
 Close-Trial
 Start-SyncTest
 Invoke-Control '独立保存，手动同步'
 if((Get-Content $mode -Raw) -ne 'independent'){throw 'Missing independent choice'}
 Open-TestReview
 Invoke-Control '确认关联当前照片 · 仅曝光'
 Invoke-Control '取消核对'
 if((Get-FileHash $record).Hash -ne $before){throw 'Cancel modified remote'}
 Open-TestReview
 Invoke-Control '确认关联当前照片 · 仅曝光'
 Invoke-Control '备份并写入尼康旁文件'
 Wait-ForControl '已写入尼康旁文件*'
 Assert-TestExposure '0.5' '0.5'
 $saved=Get-ChildItem "$settings\ExposureSync\backups" -Filter '*.nksc' -File -Recurse
 if(@($saved).Count -ne 1 -or (Get-FileHash $saved.FullName).Hash -ne $before){throw 'Backup mismatch'}
 $expected=[IO.File]::ReadAllText($original).Replace('&lt;Gain&gt;1&lt;','&lt;Gain&gt;0.50&lt;')
 if([IO.File]::ReadAllText($record) -cne $expected){throw 'Unexpected XML change'}
 Write-Result 'PASS mode cancellation and explicit manual exposure push, original packet backup verified.'
 Close-Trial
 Start-SyncTest
 Set-TestEV 0.25
 Assert-TestExposure '0.25' '0.5'
 Set-TestEV 0.50
 Invoke-Control '编辑(E)'
 Invoke-Control '选项 Ctrl+K'
 Invoke-Control '更改保存方式'
 Invoke-Control '自动同步已关联的 NEF'
 Close-Trial
 if((Get-Content $mode -Raw) -ne 'exposure-v1'){throw 'Missing automatic choice'}
 if($ReturnedSidecar){
  Copy-Item -LiteralPath $ReturnedSidecar -Destination $record -Force
 }else{
  [IO.File]::WriteAllText($record,$expected.Replace('&lt;Gain&gt;0.50&lt;','&lt;Gain&gt;0.75000059604644775&lt;'))
 }
 Start-SyncTest
 Assert-TestExposure '0.75' '0.7500006'
 Set-TestEV 0.25
 Assert-TestExposure '0.25' '0.25'
 Close-Trial
 Start-SyncTest
 try{
  (Get-Item -LiteralPath $record).IsReadOnly=$true
  Set-TestEV 0.50
  Wait-ForControl '*尼康记录待处理*'
  Assert-TestExposure '0.5' '0.25'
 }finally{(Get-Item -LiteralPath $record).IsReadOnly=$false}
 Invoke-Control '知道了'
 Close-Trial
 Start-SyncTest
 Wait-ForControl '*本地关联字段尚未同步*'
 Invoke-Control '知道了'
 Invoke-Control '文件(F)'
 Invoke-Control '保存调整*Ctrl+S'
 Wait-ForControl '已写入尼康旁文件*'
 Assert-TestExposure '0.5' '0.5'
 Write-Result 'PASS read-only sidecar left local saved, restarted and retried with File > Save.'
 Close-Trial
 Write-Result 'PASS manual mode edited only local, settings changed and persisted, automatic read on restart, automatic write on edit.'
 Set-TestRecipe '0.25'
 Copy-Item -LiteralPath $original -Destination $record -Force
 Start-SyncTest
 Wait-ForControl '*两端都改过关联字段*'
 Invoke-Control '知道了'
 Assert-TestExposure '0.25' '1.0'
 Open-TestReview
 Wait-ForControl '同步冲突*'
 Invoke-Control '确认关联当前照片 · 仅曝光'
 Invoke-Control '以尼康记录更新本地并关联'
 Assert-TestExposure '1.0' '1.0'
 Close-Trial
 Write-Result 'PASS conflicting local and Nikon changes survived restart and were resolved explicitly.'
 [IO.File]::WriteAllText($record,[IO.File]::ReadAllText($record).Replace('<nine:Rating>0','<nine:Rating>2'))
 $other=(Get-FileHash $record).Hash
 Start-SyncTest
 Wait-ForControl '*尼康记录有其他变化*'
 Invoke-Control '知道了'
 Set-TestEV 0.25
 Wait-ForControl '*尼康记录待处理*'
 Assert-TestExposure '0.25' '1.0'
 if((Get-FileHash $record).Hash -ne $other){throw 'Unrelated Nikon changes overwritten'}
 if((Get-FileHash $raw).Hash -ne $nef -or (Get-FileHash $original).Hash -ne $before){throw 'Photo or reference changed'}
 Write-Result 'PASS unrelated Nikon change blocked auto write while local edits survived. Photo and reference hashes unchanged.'
 Invoke-Control '知道了'
 Open-TestReview
 Invoke-Control '解除当前照片的同步关联'
 Wait-ForControl '已解除同步关联*'
 Close-Trial
 Start-SyncTest
 Set-TestEV 0.50
 Assert-TestExposure '0.5' '1.0'
 if((Get-FileHash $record).Hash -ne $other -or !(Test-Path -LiteralPath $saved.FullName)){throw 'Unlink changed records or removed backups'}
 Write-Result 'PASS unlinked photo stays independent on restart and retains backup.'
}finally{Close-Trial;Write-Host "Evidence: $run"}
