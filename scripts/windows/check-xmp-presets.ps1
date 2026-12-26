#Requires -Version 7.2
[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-xmp-'+[guid]::NewGuid().ToString('N')))
$src=New-Item -ItemType Directory (Join-Path $run '存储卡')
$sub=New-Item -ItemType Directory (Join-Path $src '第二天')
$dst=New-Item -ItemType Directory (Join-Path $run '相册')
$log=Join-Path $run 'results.txt'
$settings=Join-Path $run 'settings'
$photo=Join-Path $src 'a.jpg'
$raw=Join-Path $sub 'b.NEF'
$side=Join-Path $src 'a.xmp'
$local=Join-Path $dst 'NefKon Metadata\a.jpg.xmp'
$nefRecord=Join-Path $dst '第二天\NefKon Metadata\b.NEF.xmp'
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\..\samples\DSC_4301.JPG') -Destination $photo
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF') -Destination $raw
Copy-Item -LiteralPath $photo -Destination (Join-Path $src 'skip.jpg')
Copy-Item -LiteralPath $photo -Destination (Join-Path $dst 'skip.jpg')
$xml='<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:d="http://purl.org/dc/elements/1.1/" xmlns:u="urn:unknown" xmlns:p="http://ns.adobe.com/photoshop/1.0/"><rdf:Description p:City="旧城市" p:Credit="保留署名" u:keep="yes"><d:title><rdf:Alt><rdf:li xml:lang="x-default">Old Title</rdf:li><rdf:li xml:lang="zh">保留中文</rdf:li></rdf:Alt></d:title><u:field>Untouched</u:field></rdf:Description></rdf:RDF>'
Set-Content -LiteralPath $side -Value $xml -Encoding utf8NoBOM
$hashes=@{}
foreach($p in $photo,$raw,$side,(Join-Path $dst 'skip.jpg')){$hashes[$p]=(Get-FileHash -LiteralPath $p).Hash}
function Start-XmpTrial([string]$Image){
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+$settings+'" "'+$Image+'"') -WindowStyle Hidden -PassThru
 $deadline=(Get-Date).AddSeconds(40)
 while(!$proc.HasExited -and !$proc.MainWindowTitle -and (Get-Date) -lt $deadline){
    Start-Sleep -Milliseconds 250
    $proc.Refresh()
 }
 Wait-ForControl '照片 a.jpg'
}
function Set-XmpField([string]$Name,[string]$Value){
 $field=@(Get-Controls|Where-Object {$_.Current.Name -eq $Name -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit'})[-1]
 if(!$field){throw "Missing text input $Name"}
 $field.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($Value)
 Start-Sleep -Milliseconds 280
}
try{
 Start-XmpTrial $photo
 Invoke-Control '编辑(E)'
 Invoke-Control '选项 Ctrl+K'
 Invoke-Control '管理 XMP/IPTC 预设'
 Wait-ForControl '预设名称'
 Set-XmpField '预设名称' '外景'
 Set-XmpField '预设标题' '西湖 & 白鹭'
 Set-XmpField '预设关键词（每行一个）' "水鸟`n春日"
 Invoke-Control '地点'
 Invoke-Control '套用城市'
 Wait-ForControl '已选择 3 项，其中清空 1 项'
 Invoke-Control '保存预设'
 Wait-ForControl '已保存预设「外景」'
 Invoke-Control '复制预设'
 Set-XmpField '预设名称' '副本'
 Invoke-Control '保存预设'
 Wait-ForControl '已保存预设「副本」'
 Invoke-Control '删除预设'
 Invoke-Control '确认删除预设'
 Wait-ForControl '预设已删除'
 Invoke-Control '关闭预设窗口'
 Close-Trial
 $library=Get-Content -Raw -LiteralPath (Join-Path $settings 'xmp-presets.toml')
 if($library -notmatch '外景' -or $library -match '副本'){throw 'Unexpected library content'}
 Write-Result 'PASS create preset, select three items including clear, duplicate and delete.'
 Start-XmpTrial $photo
 Invoke-Control '导入'
 Set-XmpField '导入来源目录' $src.FullName
 Set-XmpField '导入目标目录' $dst.FullName
 Invoke-Control '外景'
 Wait-ForControl '写入 2 项，清空 城市'
 Invoke-Control '开始复制导入'
 Wait-ForControl '导入完成：复制 2，跳过重名 1，错误 0*写入独立 XMP 2 份'
 Close-Trial
 if(Test-Path -LiteralPath "$dst\NefKon Metadata\skip.jpg.xmp"){throw 'Applied to collision'}
 $text=Get-Content -Raw -LiteralPath $local
 foreach($fragment in 'p:City=""','p:Credit="保留署名"','保留中文','u:keep="yes"','<u:field>Untouched</u:field>','西湖 &amp; 白鹭','水鸟','春日'){
   if(!$text.Contains($fragment)){throw "Missing $fragment"}
 }
 if((Get-Content -Raw -LiteralPath $nefRecord) -notmatch '西湖 &amp; 白鹭'){throw 'No independent RAW record'}
 if((Get-FileHash -LiteralPath "$dst\第二天\b.NEF").Hash -ne $hashes[$raw] -or (Get-FileHash -LiteralPath "$dst\a.jpg").Hash -ne $hashes[$photo]){throw 'Changed copy'}
 Write-Result 'PASS restarted import merged and cleared checked fields, kept language, unknown data and credit, nested NEF and JPEG copies unchanged, collision skipped.'
 Start-XmpTrial "$dst\a.jpg"
 Invoke-Control 'XMP/IPTC'
 Wait-ForControl '已载入本地 XMP'
 Set-XmpField '说明' '保留草稿'
 Set-XmpField '标题' '将被替换'
 Invoke-Control '外景'
 Invoke-Control '套用到当前 XMP 草稿'
 Wait-ForControl '已套用「外景」*'
 Invoke-Control '保存本地 XMP'
 Wait-ForControl '已保存本地 XMP'
 $after=Get-Content -Raw -LiteralPath $local
 if($after -notmatch '保留草稿' -or $after -match '将被替换' -or $after -notmatch '西湖 &amp; 白鹭'){throw 'Unchecked draft changed'}
 Add-Content -LiteralPath $local -Value '<!--other-window-->'
 $conflictHash=(Get-FileHash -LiteralPath $local).Hash
 Set-XmpField '说明' '不应写入'
 Invoke-Control '保存本地 XMP'
 Wait-ForControl '未保存本地 XMP*磁盘记录已变化*'
 if((Get-FileHash -LiteralPath $local).Hash -ne $conflictHash){throw 'Stale record overwrote other changes'}
 foreach($p in $hashes.Keys){if((Get-FileHash -LiteralPath $p).Hash -ne $hashes[$p]){throw "Source changed: $p"}}
 Write-Result 'PASS draft merge, reload, local save, concurrent change rejected, card and original XMP hashes unchanged.'
}finally{Close-Trial;Write-Host "Evidence: $run"}
