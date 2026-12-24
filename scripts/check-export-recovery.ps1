[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$root=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-interrupt-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $root 'settings'
$photos=New-Item -ItemType Directory -Path (Join-Path $root '照片')
$log=Join-Path $root 'results.txt'
$queue=Join-Path $settings 'pending-export.toml'
$out=Join-Path $photos 'NefKon Exports'
foreach($name in 'DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF'){
 Copy-Item -LiteralPath (Join-Path $PSScriptRoot ('..\samples\'+$name)) -Destination $photos
}
$raw=Join-Path $photos 'DSC_4301.NEF'
try{
 Start-Trial
 Invoke-Control '导出'
 Invoke-Control '导出当前筛选全部'
 Invoke-Control '流水号'
 Wait-ForControl '共 4 张*0001.jpg*'
 $button=Find-Control '开始高级导出'
 $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
 $deadline=(Get-Date).AddSeconds(35)
 while(!(Test-Path -LiteralPath $queue) -or !(Select-String -LiteralPath $queue -SimpleMatch '# done 1' -Quiet)){
  if($proc.HasExited -or (Get-Date) -gt $deadline){throw 'First commit never arrived'}
  Start-Sleep -Milliseconds 20
 }
 # Kill only the test process created by Start-Trial with isolated settings.
 $proc.Kill()
 if(!$proc.WaitForExit(10000)){throw 'Test process still running'}
 $first=Join-Path $out '0001.jpg'
 $hash=(Get-FileHash -LiteralPath $first).Hash
 if(@(Get-ChildItem $out -Filter '*.jpg').Count -ne 1){throw 'Missed the interruption window'}
 Start-Trial
 Invoke-Control '导出'
 Wait-ForControl '高级导出剩余 3 张*'
 if(@(Get-ChildItem $out -Filter '*.jpg').Count -ne 1){throw 'Unexpected automatic restart'}
 Invoke-Control '重试高级导出剩余项'
 Wait-ForControl '高级导出完成：3 张，失败 0 张*'
 foreach($n in 1..4){
  if(!(Test-Path -LiteralPath (Join-Path $out ('{0:d4}.jpg' -f $n)))){throw "Missing file $n"}
 }
 if((Test-Path -LiteralPath $queue) -or (Get-FileHash -LiteralPath $first).Hash -ne $hash -or @(Get-ChildItem $out -Filter '*.jpg').Count -ne 4){throw 'Unexpected recovery result'}
 Write-Result 'PASS forced exit after first Z30 JPEG, three pending, manual recovery, four unique outputs, first hash unchanged.'
}finally{Close-Trial;Write-Host "Test directory: $root"}
