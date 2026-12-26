#Requires -Version 7.2
[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$lab=Join-Path (Split-Path $exe) 'nefkon-lab.exe'
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-deliver-xmp-'+[guid]::NewGuid().ToString('N')))
$log=Join-Path $run 'results.txt'
$settings=Join-Path $run 'settings'
$src=New-Item -ItemType Directory (Join-Path $run '图库')
$metadata=New-Item -ItemType Directory (Join-Path $src 'NefKon Metadata')
$out=Join-Path $src 'NefKon Exports'
$photos=@('DSC_4301.NEF','DSC_4345.NEF')
$hashes=@{}
foreach($name in $photos) {
 $file=Join-Path $src $name
 Copy-Item -LiteralPath (Join-Path $PSScriptRoot "..\..\samples\$name") -Destination $file
 $hashes[$name]=(Get-FileHash -LiteralPath $file).Hash
 $xml='<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:d="http://purl.org/dc/elements/1.1/" xmlns:u="urn:unknown"><rdf:Description u:private="no-foreign-property"><d:title><rdf:Alt><rdf:li xml:lang="x-default">拍摄 '+$name+'</rdf:li><rdf:li xml:lang="zh">OtherLanguage</rdf:li></rdf:Alt></d:title><d:subject><rdf:Bag><rdf:li>水鸟</rdf:li><rdf:li>荷塘</rdf:li></rdf:Bag></d:subject></rdf:Description></rdf:RDF>'
 Set-Content -LiteralPath "$metadata\$name.xmp" -Value $xml -Encoding utf8NoBOM
}
function Start-XmpDelivery([string]$Image) {
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+$settings+'" "'+$Image+'"') -WindowStyle Hidden -PassThru
 $deadline=(Get-Date).AddSeconds(40)
 while(!$proc.HasExited -and !$proc.MainWindowTitle -and (Get-Date) -lt $deadline){
    Start-Sleep -Milliseconds 250
    $proc.Refresh()
 }
 Wait-ForControl ('照片 '+(Split-Path -Leaf $Image))
}
function Enable-XmpDelivery{
 Invoke-Control '保留标准拍摄 EXIF（不含 GPS、序列号和 MakerNote）'
 Invoke-Control '嵌入已保存的本地 XMP（含地点文字）'
 Invoke-Control '限制长边'
}
Add-Type -AssemblyName PresentationCore
function Read-WindowsMetadata([string]$Path){
 $stream=[IO.File]::OpenRead($Path)
 try{
    $decoder=[Windows.Media.Imaging.BitmapDecoder]::Create($stream,[Windows.Media.Imaging.BitmapCreateOptions]::PreservePixelFormat,[Windows.Media.Imaging.BitmapCacheOption]::OnLoad)
    $frame=$decoder.Frames[0]
    $meta=$frame.Metadata
    [pscustomobject]@{File=(Split-Path -Leaf $Path);Title=$meta.Title;Keywords=($meta.Keywords -join ',');Camera=$meta.CameraModel;Width=$frame.PixelWidth;Height=$frame.PixelHeight;BPP=$frame.Format.BitsPerPixel}
 }finally{$stream.Dispose()}
}
function Assert-XmpDelivery([string]$Path,[string]$SourceName,[int]$ExpectedBits=24){
 $wic=Read-WindowsMetadata $Path
 if($wic.Title -ne "拍摄 $SourceName" -or $wic.Keywords -ne '水鸟,荷塘' -or $wic.Camera -ne 'NIKON Z 30' -or $wic.BPP -ne $ExpectedBits -or [Math]::Max($wic.Width,$wic.Height) -ne 2000){
    throw "Windows decoder mismatch $wic"
 }
 Write-Result "PASS Windows independent decoder $wic"
 $read=(& $lab embedded-xmp $Path|Out-String)
 if($LASTEXITCODE -or !$read.Contains('拍摄 '+$SourceName) -or !$read.Contains('水鸟') -or !$read.Contains('荷塘') -or $read.Contains('后来')){throw "Unexpected delivered XMP in $Path $read"}
 $record=(& $lab metadata $Path|Out-String)
 if($LASTEXITCODE -or $record -notmatch 'NIKON Z 30'){throw "Lost standard EXIF: $record"}
 $fileText=[Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($Path))
 if($fileText.Contains('no-foreign-property') -or $fileText.Contains('OtherLanguage')){throw 'Copied fields outside allowlist'}
}
$first=Join-Path $src $photos[0]
$second=Join-Path $src $photos[1]
$offline=Join-Path $run 'offline.NEF'
try{
 Start-XmpDelivery $first
 Invoke-Control '导出'
 Invoke-Control '导出当前筛选全部'
 Invoke-Control '流水号'
 Enable-XmpDelivery
 Wait-ForControl '共 2 张*0001.jpg*'
 Move-Item -LiteralPath $second -Destination $offline
 try{
  Invoke-Control '开始高级导出'
  Wait-ForControl '高级导出完成：1 张，失败 1 张*'
 }finally{ Move-Item -LiteralPath $offline -Destination $second }
 Close-Trial
 Assert-XmpDelivery "$out\0001.jpg" $photos[0]
 $firstHash=(Get-FileHash -LiteralPath "$out\0001.jpg").Hash
 $record=Join-Path $metadata ($photos[1]+'.xmp')
 $updated=(Get-Content -LiteralPath $record -Raw).Replace('拍摄','后来')
 Set-Content -LiteralPath $record -Value $updated -Encoding utf8NoBOM
 Start-XmpDelivery $first
 Invoke-Control '导出'
 Wait-ForControl '剩余 1 张含本地 XMP 快照'
 Invoke-Control '重试高级导出剩余项'
 Wait-ForControl '高级导出完成：1 张，失败 0 张*'
 Close-Trial
 Assert-XmpDelivery "$out\0002.jpg" $photos[1]
 if((Get-FileHash -LiteralPath "$out\0001.jpg").Hash -ne $firstHash){throw 'Retry rewrote first output'}
 Write-Result 'PASS JPEG EXIF and XMP, restart retained the queued text and identifier for the offline frame; private XML and extra translations omitted.'
 Start-XmpDelivery $first
 Invoke-Control '导出'
 Wait-ForControl '高级导出目标'
 # The RAW quick-export panel offers a second TIFF action. Choose only the advanced selector.
 $format=@(Get-Controls|Where-Object {$_.Current.Name -eq 'TIFF 16 位'})[-1]
 $pattern=$null
 if($format.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pattern)){$pattern.Select()}
 else{$format.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()}
 Wait-ForControl 'LZW 压缩'
 Wait-ForControl '共 1 张*DSC_4301_export.tif*'
 Enable-XmpDelivery
 Invoke-Control '开始高级导出'
 Wait-ForControl '高级导出完成：1 张，失败 0 张*'
 Close-Trial
 $tiff=Join-Path $out 'DSC_4301_export.tif'
 Assert-XmpDelivery $tiff $photos[0] 48
 Start-XmpDelivery $first
 Invoke-Control '导出'
 Wait-ForControl '高级导出目标'
 Invoke-Control 'TIFF 8 位'
 Wait-ForControl 'LZW 压缩'
 Enable-XmpDelivery
 Invoke-Control '开始高级导出'
 Wait-ForControl '高级导出完成：1 张，失败 0 张*'
 Close-Trial
 Assert-XmpDelivery "$out\DSC_4301_export_2.tif" $photos[0]
 Start-XmpDelivery $tiff
 Invoke-Control 'XMP/IPTC'
 Invoke-Control '读取成片内嵌 XMP'
 Wait-ForControl '已读取成片内嵌 XMP*'
 $title=@(Get-Controls|Where-Object {$_.Current.Name -eq '标题' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit'})[0]
 if($title.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).Current.Value -ne '拍摄 DSC_4301.NEF'){throw 'Editor did not load delivered title'}
 foreach($name in $photos){
   if((Get-FileHash -LiteralPath "$src\$name").Hash -ne $hashes[$name]){throw 'Changed RAW'}
 }
 Write-Result 'PASS RGB16 TIFF contains EXIF and embedded XMP, editor read back Chinese title. Both source hashes unchanged.'
}finally{Close-Trial;Write-Host "Evidence: $run"}
