[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-folders-'+[guid]::NewGuid().ToString('N')))
$inputDir=New-Item -ItemType Directory (Join-Path $run '图库')
$sub=New-Item -ItemType Directory (Join-Path $inputDir '第一天\外景')
$other=New-Item -ItemType Directory (Join-Path $inputDir '第二天')
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$a=Join-Path $inputDir 'a.jpg'
$b=Join-Path $sub 'b.jpg'
$c=Join-Path $other 'c.jpg'
$offline=Join-Path $run 'offline.jpg'
$out=New-Item -ItemType Directory (Join-Path $inputDir 'NefKon Exports')
$old=New-Item -ItemType Directory (Join-Path $out '选片')
$previous=Join-Path $old '上一批.jpg'
$batch=Join-Path $out '选片_2'
$queue=Join-Path $settings 'pending-export.toml'
$hashes=@{}
foreach($p in $a,$b,$c,$previous){
 Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\..\samples\DSC_4301.JPG') -Destination $p
 $hashes[$p]=(Get-FileHash -LiteralPath $p).Hash
}
function Start-FolderTrial {
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+$settings+'" "'+$a+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl '照片 a.jpg'
 Invoke-Control '导出'
}
function Set-DeliveryField([string]$Name,[string]$Value){
 $field=Find-Control $Name
 if(!$field){throw "Missing $Name"}
 $field.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($Value)
 Start-Sleep -Milliseconds 300
}
function Assert-Delivered([string]$Path) {
 if(!(Test-Path -LiteralPath $Path -PathType Leaf) -or (Get-Item -LiteralPath $Path).Length -lt 2000){throw "Missing output $Path"}
 $stream=[IO.File]::OpenRead($Path)
 try {if($stream.ReadByte() -ne 255 -or $stream.ReadByte() -ne 216){throw "Invalid JPEG $Path"}}finally{$stream.Dispose()}
 (Get-FileHash -LiteralPath $Path).Hash
}
try{
 Start-FolderTrial
 Invoke-Control '导出当前筛选全部'
 Invoke-Control '包含子文件夹（同步图库）'
 Wait-ForControl '已排除目标文件夹中的 1 张照片'
 Invoke-Control '保留原目录结构'
 Invoke-Control '每批新建子文件夹'
 Set-DeliveryField '批次文件夹名称' '..'
 Wait-ForControl '批次文件夹名称无效*'
 if((Find-Control '开始高级导出').Current.IsEnabled){throw 'Invalid batch name accepted'}
 Set-DeliveryField '批次文件夹名称' '选片'
 Invoke-Control '原名加流水号'
 Set-DeliveryField '高级导出前缀' '旅行_'
 Set-DeliveryField '高级导出后缀' '_交付'
 Wait-ForControl '共 3 张*旅行_a_0001_交付.jpg*'
 Move-Item -LiteralPath $b -Destination $offline
 try{
  Invoke-Control '开始高级导出'
  Wait-ForControl '高级导出完成：2 张，失败 1 张*'
 }finally{Move-Item -LiteralPath $offline -Destination $b}
 $first=Join-Path $batch '旅行_a_0001_交付.jpg'
 $second=Join-Path $batch '第一天\外景\旅行_b_0002_交付.jpg'
 $third=Join-Path $batch '第二天\旅行_c_0003_交付.jpg'
 $h1=Assert-Delivered $first
 $h3=Assert-Delivered $third
 Close-Trial
 if(!(Test-Path -LiteralPath $queue) -or (Test-Path -LiteralPath $second)){throw 'Missing retry or unexpected output'}
 Start-FolderTrial
 Wait-ForControl '高级导出剩余 1 张*选片_2*'
 Invoke-Control '高级导出待处理文件'
 Wait-ForControl '*第一天*旅行_b_0002_交付.jpg'
 $block=Join-Path $batch '第一天'
 Set-Content -LiteralPath $block -Value 'occupied path'
 $blockHash=(Get-FileHash -LiteralPath $block).Hash
 Invoke-Control '重试高级导出剩余项'
 Wait-ForControl '高级导出完成：0 张，失败 1 张*'
 Close-Trial
 if(!(Test-Path -LiteralPath $queue) -or (Get-FileHash -LiteralPath $block).Hash -ne $blockHash){throw 'Unwritable branch lost the pending queue or changed its blocking file'}
 Move-Item -LiteralPath $block -Destination (Join-Path $run 'block.txt')
 Start-FolderTrial
 Wait-ForControl '高级导出剩余 1 张*选片_2*'
 Invoke-Control '重试高级导出剩余项'
 Wait-ForControl '高级导出完成：1 张，失败 0 张*'
 Wait-ForControl '浏览导出目标'
 $null=Assert-Delivered $second
 if((Test-Path -LiteralPath $queue) -or (Test-Path -LiteralPath "$out\选片_3") -or @(Get-ChildItem -LiteralPath $out -Recurse -File).Count -ne 4 -or (Assert-Delivered $first) -ne $h1 -or (Assert-Delivered $third) -ne $h3){throw 'Retry changed existing outputs, created another batch, or left pending work'}
 Write-Result 'PASS blocked output branch left both the blocking file and pending entry intact.'
 Write-Result 'PASS recursive export excluded previous output, rejected traversal, chose unique batch, preserved nested folders and recovered only item 0002 after restart.'
 Close-Trial
 Start-FolderTrial
 Invoke-Control '导出当前筛选全部'
 Invoke-Control '包含子文件夹（同步图库）'
 Wait-ForControl '已排除目标文件夹中的 4 张照片'
 Invoke-Control '原片所在文件夹'
 Invoke-Control '原名'
 Wait-ForControl '共 7 张*'
 # Explicit selection within the recursive gallery avoids exporting previous deliveries.
 Invoke-Control '当前导出照片'
 Wait-ForControl '共 1 张*首张 a.jpg*'
 $orphan=Join-Path $inputDir 'NefKon Edits\a_2.jpg.toml'
 $null=New-Item -ItemType Directory -Path (Split-Path $orphan) -Force
 Set-Content -LiteralPath $orphan -Value 'reserved edit'
 $hashes[$orphan]=(Get-FileHash -LiteralPath $orphan).Hash
 Invoke-Control '开始高级导出'
 Wait-ForControl '高级导出完成：1 张，失败 0 张*'
 $null=Assert-Delivered (Join-Path $inputDir 'a_3.jpg')
 if(Test-Path -LiteralPath "$inputDir\a_2.jpg"){throw 'Orphan edit name was reused'}
 foreach($p in $hashes.Keys){
  if((Get-FileHash -LiteralPath $p).Hash -ne $hashes[$p]){throw "Source or prior output changed $p"}
 }
 Write-Result 'PASS original-folder JPEG collision preserved all source and prior output bytes.'
}finally{Close-Trial;Write-Host "Evidence: $run"}
