[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-numbered-'+[guid]::NewGuid().ToString('N')))
$folder=New-Item -ItemType Directory (Join-Path $run 'photos')
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$raw=Join-Path $folder 'a.png'
$second=Join-Path $folder 'b.png'
$offline=Join-Path $run 'b.png'
$out=New-Item -ItemType Directory (Join-Path $folder 'NefKon Exports')
$existing=Join-Path $out '0001.jpg'
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\..\docs\media\workspace.png') -Destination $raw
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\..\docs\media\compare.png') -Destination $second
Set-Content -LiteralPath $existing -Value 'do not replace'
function Start-ExportTrial {
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl '照片 b.png'
}
$queue=Join-Path $settings 'pending-export.toml'
try{
 Start-ExportTrial
 Invoke-Control '编辑(E)'
 Invoke-Control '全选 Ctrl+A'
 Invoke-Control '导出'
 Invoke-Control '仅导出多选照片'
 Invoke-Control '流水号'
 Wait-ForControl '共 2 张*0001.jpg*'
 Move-Item -LiteralPath $second -Destination $offline
 try{
  Invoke-Control '开始高级导出'
  Wait-ForControl '高级导出完成：1 张，失败 1 张*'
 }finally{Move-Item -LiteralPath $offline -Destination $second}
 if(!(Test-Path -LiteralPath "$out\0001_2.jpg") -or (Get-Content $existing) -ne 'do not replace'){throw 'Incorrect collision handling'}
 $first=(Get-FileHash -LiteralPath "$out\0001_2.jpg").Hash
 Close-Trial
 if(!(Test-Path -LiteralPath $queue) -or !(Select-String -LiteralPath $queue -SimpleMatch '# done 1' -Quiet)){throw 'No saved progress'}
 Start-ExportTrial
 Invoke-Control '导出'
 Wait-ForControl '高级导出剩余 1 张*'
 Invoke-Control '重试高级导出剩余项'
 Wait-ForControl '高级导出完成：1 张，失败 0 张*'
 if(!(Test-Path -LiteralPath "$out\0002.jpg") -or @(Get-ChildItem $out -File).Count -ne 3 -or (Get-FileHash "$out\0001_2.jpg").Hash -ne $first){throw 'Retry renumbered, overwrote, or duplicated files'}
 if(Test-Path -LiteralPath $queue){throw 'Finished queue was not cleared'}
 Write-Result 'PASS selected-only export preserved collision, restarted, retried just file 0002 with original number and kept completed bytes.'
}finally{Close-Trial;Write-Host "Test directory: $run"}
