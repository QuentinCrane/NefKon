[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-culling'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$photos=New-Item -ItemType Directory -Path (Join-Path $run 'photos')
$recipe=New-Item -ItemType Directory -Path (Join-Path $photos 'NefKon Edits')
$names=@('DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF')
$hash=@{}
$log=Join-Path $run 'results.txt'
for($i=0;$i -lt $names.Count;$i++){
  $n=$names[$i];$src=Join-Path $PSScriptRoot ('..\..\samples\'+$n)
  $hash[$n]=(Get-FileHash $src).Hash;Copy-Item $src $photos
  @('version = 2','[edits]',('ev = '+(0.1*$i).ToString('0.00',[cultureinfo]::InvariantCulture)),'rating = 0',('label = '+($i+1))) | Set-Content -Encoding ascii (Join-Path $recipe ($n+'.toml'))
}
$raw=Join-Path $photos $names[0]
try{
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*'
 Invoke-Control '编辑(E)';Invoke-Control '全选 Ctrl+A'
 Invoke-Control '编辑(E)';Invoke-Control '连拍审片工作台…'
 Wait-ForControl '本组 4 张*';Invoke-Control '比较本批'
 Wait-ForControl '*DSC_4301.NEF*已就绪*';Wait-ForControl '*DSC_4345.NEF*已就绪*'
 $s=Find-Control '整组曝光 EV'
 $s.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue(0.25)
 Invoke-Control '应用整组微调'
 Wait-ForControl '已更新 4 / 4 张*'
 Wait-ForControl 'RAW 显影*+0.25 EV*'
 # The culling window rates only the active photo; advances through actual compare panes.
 Invoke-Control '保留并前进';Wait-ForControl '当前：DSC_4333.NEF'
 Invoke-Control '待删除并前进';Wait-ForControl '当前：DSC_4335.NEF'
 Wait-ForControl '本组 4 张 · 保留 1 · 待删除 1 · 未决定 2'
 Invoke-Control '撤销整组微调'
 Wait-ForControl '已撤销 4 / 4 张*'
 Wait-ForControl '本组 4 张 · 保留 1 · 待删除 1 · 未决定 2'
 $deadline=(Get-Date).AddSeconds(12)
 do{
   $restored=$true
   for($i=0;$i -lt $names.Count;$i++){
     $v=Get-Content -LiteralPath (Join-Path $recipe ($names[$i]+'.toml')) -Raw
     $value=[regex]::Match($v,'(?m)^ev = ([-.0-9]+)')
     $rating=@(1,-1,0,0)[$i]
     if(!$value.Success -or [Math]::Abs([double]$value.Groups[1].Value-0.1*$i) -gt 0.001 -or $v -notmatch "(?m)^rating = $rating\s*$" -or $v -notmatch "(?m)^label = $($i+1)\s*$"){$restored=$false}
   }
   if(!$restored){Start-Sleep -Milliseconds 200}
 }until($restored -or (Get-Date) -gt $deadline)
 if(!$restored){throw 'Undo failed to preserve four original exposures and later ratings'}
 Invoke-Control '重做整组微调'
 Wait-ForControl '已重做 4 / 4 张*'
 Wait-ForControl '本组 4 张 · 保留 1 · 待删除 1 · 未决定 2'
 Write-Result 'PASS batch undo restored the original exposure in all four files without changing later ratings or labels. Redo accepted.'
 Close-Trial
 for($i=0;$i -lt $names.Count;$i++){
  $n=$names[$i];$p=Join-Path $recipe ($n+'.toml');$v=Get-Content $p -Raw
  $target=0.25+0.1*$i
  $actual=[double]([regex]::Match($v,'(?m)^ev = ([-.0-9]+)').Groups[1].Value)
  if([Math]::Abs($actual-$target) -gt 0.001){throw "Expected $target but got $actual for $n"}
  $rating=@(1,-1,0,0)[$i]
  if($v -notmatch "(?m)^rating = $rating\s*$" -or $v -notmatch "(?m)^label = $($i+1)\s*$"){throw "Review metadata incorrect for $n"}
  if((Get-FileHash (Join-Path $photos $n)).Hash -ne $hash[$n] -or (Get-FileHash (Join-Path $PSScriptRoot ('..\..\samples\'+$n))).Hash -ne $hash[$n]){throw "Original changed: $n"}
 }
 Write-Result 'PASS real four-RAW compare, simultaneous relative exposure preserving per-photo differences and labels, keep/reject advances, safe persistence + unchanged source and copies.'
 $burst=New-Item -ItemType Directory -Path (Join-Path $run 'burst')
 foreach($i in 1..6){Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF') -Destination (Join-Path $burst ("Burst_00$i.NEF"))}
 $settings=Join-Path $run 'settings-auto';$raw=Join-Path $burst 'Burst_001.NEF'
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*';Invoke-Control '编辑(E)';Invoke-Control '连拍审片工作台…'
 Wait-ForControl '组 1 / 1';Wait-ForControl '本组 6 张*'
 Invoke-Control '比较本批';Wait-ForControl '*Burst_004.NEF*已就绪*'
 Invoke-Control '100% 原尺寸';Wait-ForControl '*Burst_001.NEF*已就绪 100%*';Wait-ForControl '*Burst_004.NEF*已就绪 100%*'
 Invoke-Control '跨批固定当前照片';Wait-ForControl '固定：Burst_001.NEF'
 Wait-ForControl '*Burst_001.NEF*已就绪 100%*';Wait-ForControl '*Burst_004.NEF*已就绪 100%*'
 Invoke-Control '下一批';Wait-ForControl '当前：Burst_005.NEF'
 Wait-ForControl '*Burst_001.NEF*已就绪 100%*';Wait-ForControl '*Burst_006.NEF*已就绪 100%*'
 Invoke-Control '本批联动缩放和平移';Invoke-Control '适合窗口'
 Wait-ForControl '*Burst_005.NEF*已就绪*';Wait-ForControl '*Burst_001.NEF*已就绪 100%*'
 if(Find-Control '*Burst_005.NEF*已就绪 100%*'){throw 'Unlinked current photo did not return to fit'}
 Invoke-Control '将当前换为固定候选';Wait-ForControl '固定：Burst_005.NEF'
 Wait-ForControl '当前：Burst_001.NEF';Wait-ForControl '*Burst_001.NEF*已就绪 100%*';Wait-ForControl '*Burst_005.NEF*已就绪*'
 if(Find-Control '*Burst_005.NEF*已就绪 100%*'){throw 'New fixed candidate lost its independent fit viewport'}
 Invoke-Control '取消固定本组';Wait-ForControl '当前：Burst_001.NEF'
 Close-Trial
 if(Test-Path (Join-Path $burst 'NefKon Edits')){throw 'Grouping created edits'}
 Write-Result 'PASS six disposable NEF copies with identical timestamps: capture-time groups, linked full-resolution comparison across pin and page changes, independent fit/native zoom, candidate promotion with former candidate retained in view; no edit records created.'

}catch{if($proc -and !$proc.HasExited){Get-Controls|ForEach-Object {$_.Current.Name}|Select-String '审片|本组|整组|当前|微调|EV'|Select-Object -First 30|Write-Host};throw}finally{Close-Trial;Write-Host "Evidence: $run"}
