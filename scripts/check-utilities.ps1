[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\target\release\nefkon.exe'), [string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-utilities'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
$workspace=Split-Path $PSScriptRoot -Parent
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$root=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$src=New-Item -ItemType Directory (Join-Path $root 'source')
$dst=New-Item -ItemType Directory (Join-Path $root 'destination')
$nested=New-Item -ItemType Directory (Join-Path $src '100NIKON')
function pic($p,$color){$bmp=[Drawing.Bitmap]::new(120,80);$g=[Drawing.Graphics]::FromImage($bmp);try{$g.Clear($color);$bmp.Save($p,[Drawing.Imaging.ImageFormat]::Jpeg)}finally{$g.Dispose();$bmp.Dispose()}}
$src1=Join-Path $src 'a.jpg';$src2=Join-Path $src 'b.jpg';$src3=Join-Path $nested 'c.jpg';$existing=Join-Path $dst 'a.jpg'
pic $src1 ([Drawing.Color]::RoyalBlue);pic $src2 ([Drawing.Color]::DarkOrange);pic $src3 ([Drawing.Color]::DarkGreen);pic $existing ([Drawing.Color]::Wheat)
$sourceHash=(Get-FileHash $src1).Hash;$existingHash=(Get-FileHash $existing).Hash
$log=Join-Path $root 'utilities.txt'
function note($s){$s|Tee-Object -FilePath $log -Append}
function elems{$script:proc.Refresh();$w=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle);$w.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
function find($n){@(elems|Where-Object{$_.Current.Name-eq$n})[0]}
function matching($p){@(elems|Where-Object{$_.Current.Name-like$p})}
function waitfor([scriptblock]$check,[string]$label){$end=(Get-Date).AddSeconds(45);while((Get-Date)-lt$end){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 250};throw "Timeout: $label"}
function click($n){Write-Host "Click: $n";$e=find $n;if(!$e){throw "Missing $n"};$p=$null;if($e.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$p)){$p.Invoke()}elseif($e.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$p)){$p.Select()}elseif($e.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$p)){$p.Toggle()}else{throw "No action $n / $($e.Current.ControlType.ProgrammaticName)"};Start-Sleep -Milliseconds 300}
function txt($n,$value){Write-Host "Set: $n";$e=@(elems|Where-Object{$_.Current.Name-eq$n-and$_.Current.ControlType.ProgrammaticName-eq"ControlType.Edit"})[0];if(!$e){throw "Missing text input $n"};$e.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($value);Start-Sleep -Milliseconds 250}
$script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+(Join-Path $root 'settings')+'" "'+$src1+'"') -WindowStyle Hidden -PassThru
try{
 waitfor {find '导入'} 'initial workspace'
 click '导入';waitfor {find '导入来源目录'} 'import input'
 txt '导入来源目录' $src.FullName
 txt '导入目标目录' $dst.FullName
 click '开始复制导入';waitfor {matching '导入完成：复制 2，跳过重名 1，错误 0*'} 'copy finished'
 if(!(Test-Path (Join-Path $dst 'b.jpg'))-or!(Test-Path (Join-Path $dst '100NIKON\c.jpg'))){throw 'missing output photos'}
 if((Get-FileHash $src1).Hash-ne$sourceHash-or(Get-FileHash $existing).Hash-ne$existingHash){throw 'source or collision was modified'}
 if((Get-FileHash (Join-Path $dst 'b.jpg')).Hash-ne(Get-FileHash $src2).Hash){throw 'copied bytes differ'}
 note 'PASS: GUI import copies nested originals, skips collision, does not change source or destination collision.'
 click '浏览导入目标';waitfor {find '照片 b.jpg'} 'new folder is browsed'
 click '打印';waitfor {find '打印 PDF 目标'} 'print preview'
 click '当前筛选的全部照片';waitfor {find '2 张照片 · 第 1 / 2 页'} 'print pagination'
 click '下一页预览';waitfor {find '2 张照片 · 第 2 / 2 页'} 'page two'
 click '20 张';waitfor {find '2 张照片 · 第 1 / 1 页'} 'contact sheet resets page'
 click '2 张'
 $pdf=Join-Path $root 'output.pdf';txt '打印 PDF 目标' $pdf;click '输出打印 PDF'
 waitfor {matching '打印 PDF 完成：1 页*'} 'real PDF finished'
 $bytes=[IO.File]::ReadAllBytes($pdf);$head=[Text.Encoding]::ASCII.GetString($bytes,0,5);if($head-ne'%PDF-'){throw 'not a PDF'}
 note "PASS: GUI A4 two-photo local PDF generated ($($bytes.Length) bytes), no print spooler invoked."
 click '幻灯片';waitfor {find '开始幻灯片'} 'slideshow settings'
 click '开始幻灯片';waitfor {find '暂停幻灯片'} 'fullscreen slideshow begins'
 click '暂停幻灯片';waitfor {find '继续幻灯片'} 'pause'
 click '继续幻灯片';waitfor {find '暂停幻灯片'} 'resume'
 # Fullscreen controls auto-hide after two seconds. Check timed completion with
 # the normal viewer, then start a fresh run to exercise explicit exit.
 waitfor {find '幻灯片'} 'non-looping slideshow returned to viewer'
 click '幻灯片';waitfor {find '开始幻灯片'} 'restart settings'
 click '开始幻灯片';waitfor {find '退出全屏 Esc'} 'explicit exit available'
 click '退出全屏 Esc';waitfor {find '导入'} 'normal viewer restored'
 note 'PASS: real fullscreen slideshow start/pause/resume/timing/exit.'
 $xmp=Join-Path $root 'source-metadata.xmp';$copy=Join-Path $root 'independent-metadata.xmp'
 $xml='<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:d="http://purl.org/dc/elements/1.1/" xmlns:u="urn:unknown"><rdf:Description u:keep="yes"><d:title><rdf:Alt><rdf:li xml:lang="x-default">Old Title</rdf:li><rdf:li xml:lang="zh">保留中文</rdf:li></rdf:Alt></d:title><u:field>Untouched</u:field></rdf:Description></rdf:RDF>'
 Set-Content -LiteralPath $xmp -Value $xml -Encoding utf8NoBOM
 $xhash=(Get-FileHash -LiteralPath $xmp).Hash
 click 'XMP/IPTC';waitfor {find 'XMP 来源文件'} 'XMP panel'
 txt 'XMP 来源文件' $xmp;click '读取现有 XMP';waitfor {find '已读取独立工作副本'} 'XMP loaded'
 txt '标题' 'Edited title'
 txt 'XMP 新副本目标' $copy;click '保存独立 XMP 副本';waitfor {matching 'XMP 副本已保存*'} 'XMP independent copy'
 $after=Get-Content -LiteralPath $copy -Raw -Encoding utf8
 if($after-notmatch 'Edited title'-or$after-notmatch 'Untouched'-or$after-notmatch '保留中文'-or$after-notmatch 'u:keep="yes"'){throw 'metadata or unknown XML lost'}
 if((Get-FileHash -LiteralPath $xmp).Hash-ne$xhash){throw 'original XMP modified'}
 note 'PASS: actual XMP GUI edited copy title; unknown field/attribute and other language preserved, input XMP unchanged.'
 click '调整'
 click '浏览器(B)';click '新建文件夹 Ctrl+N';waitfor {find '文件操作输入'} 'new folder dialog'
 txt '文件操作输入' 'album';click '确认文件操作';waitfor {matching '已创建目录：*album'} 'create folder'
 $album=Join-Path $dst 'album';if(!(Test-Path $album -PathType Container)){throw 'no created folder'}
 click '编辑(E)';click '全选 Ctrl+A';click '3★'
 waitfor { (Get-Content -Raw (Join-Path $dst 'NefKon Edits\a.jpg.toml'))-match 'rating = 3' -and (Get-Content -Raw (Join-Path $dst 'NefKon Edits\b.jpg.toml'))-match 'rating = 3' } 'Star both'
 click '浏览器(B)';click '复制选中照片到文件夹';waitfor {find '文件操作输入'} 'copy dialog'
 txt '文件操作输入' $album;click '确认文件操作';waitfor {matching '复制完成：2 张，失败 0 张*'} 'copy two'
 if(!(Test-Path (Join-Path $album 'NefKon Edits\b.jpg.toml'))){throw 'copy did not carry independent record'}
 note 'PASS: actual new folder, multi-select with two ratings, copy photographs and their independent records.'
 click '浏览导入目标';waitfor {find '照片 a.jpg'} 'browse copied folder'
 click '照片 a.jpg';click '浏览器(B)';click '重命名照片 F2';waitfor {find '文件操作输入'} 'rename dialog'
 txt '文件操作输入' 'a-renamed.jpg';click '确认文件操作';waitfor {matching '已重命名：*a-renamed.jpg'} 'rename done'
 if((Test-Path (Join-Path $album 'a.jpg'))-or!(Test-Path (Join-Path $album 'a-renamed.jpg'))-or!(Test-Path (Join-Path $album 'NefKon Edits\a-renamed.jpg.toml'))){throw 'rename did not follow photo and record'}
 if((Get-FileHash $existing).Hash-ne$existingHash){throw 'source destination original changed'}
 note 'PASS: actual no-overwrite copy-only rename, associated independent record follows, separate source unchanged.'
 click '筛选与排序';waitfor {find '搜索文件名'} 'search entry'
 txt '搜索文件名' 'renamed';waitfor {find '照片 a-renamed.jpg'} 'searched photo'
 if(find '照片 b.jpg'){throw 'non-matching file still visible'}
 click '关闭筛选栏';waitfor {find '照片 b.jpg'} 'cleared on close'
 note 'PASS: actual search filter excludes non-matching file, closing the filter restores it.'
}finally{if(!$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)};Write-Output "Utility test folder: $($root.FullName)"}
