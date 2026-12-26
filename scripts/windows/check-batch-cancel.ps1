[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-batch-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$queue=Join-Path $settings 'pending-raw.toml'
$out=Join-Path $run 'NefKon Exports'
$names=@('DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF')
foreach($name in $names){
 Copy-Item -LiteralPath (Join-Path $PSScriptRoot ('..\..\samples\'+$name)) -Destination $run
}
$raw=Join-Path $run $names[0]
try{
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*'
 Invoke-Control '批量导出与复制调整'
 Invoke-Control '批量 JPEG'
 Wait-ForControl '当前照片完成后停止'
 Invoke-Control '当前照片完成后停止'
 Wait-ForControl '重试未完成项'
 Close-Trial
 $files=@(Get-ChildItem -LiteralPath $out -Filter '*.jpg')
 $remaining=$names.Count-$files.Count
 if($remaining -lt 1 -or $remaining -gt 3){throw "Did not stop between files: $remaining left"}
 $saved=Get-FileHash -LiteralPath $files.FullName
 $original=[IO.File]::ReadAllBytes($queue)
 $advanced=Join-Path $settings 'pending-export.toml'
 if(Test-Path -LiteralPath $advanced){throw 'Advanced queue was modified'}
 Start-Trial
 Invoke-Control '编辑(E)'
 Wait-ForControl "上批剩余 $remaining 张*"
 # A stale window must never erase a replacement or unreadable manifest.
 [IO.File]::WriteAllText($queue,'incomplete test queue')
 Invoke-Control '放弃剩余队列'
 if([IO.File]::ReadAllText($queue) -ne 'incomplete test queue'){throw 'Discard overwrote a changed manifest'}
 Close-Trial
 Start-Trial
 Invoke-Control '编辑(E)'
 Wait-ForControl '重新读取批量队列'
 if(Find-Control '重试未完成项'){throw 'Untrusted queue became actionable'}
 [IO.File]::WriteAllBytes($queue,$original)
 Invoke-Control '重新读取批量队列'
 if(!(Find-Control '放弃剩余队列')){Invoke-Control '编辑(E)'}
 Wait-ForControl "上批剩余 $remaining 张*"
 Invoke-Control '放弃剩余队列'
 Close-Trial
 if((Test-Path -LiteralPath $queue) -or @(Get-ChildItem -LiteralPath $out -Filter '*.jpg').Count -ne $files.Count){throw 'Discard changed output or left a pending queue'}
 foreach($entry in $saved){if((Get-FileHash -LiteralPath $entry.Path).Hash -ne $entry.Hash){throw 'Completed output changed'}}
 Start-Trial
 Invoke-Control '编辑(E)'
 if((Find-Control '重试未完成项') -or (Find-Control '放弃剩余队列')){throw 'Discarded work reappeared'}
 Write-Result "PASS stopped with $remaining left, stale discard rejected, unreadable queue protected, restored, discarded and restarted. Completed outputs unchanged."
}finally{Close-Trial;Write-Host "Test directory: $run"}
