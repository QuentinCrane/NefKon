[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),[string]$Source=(Join-Path $PSScriptRoot '..\..\samples'),[string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-acceptance'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$lab=(Resolve-Path (Join-Path (Split-Path $exe) 'nefkon-lab.exe')).Path
$d=Join-Path $WorkRoot ([guid]::NewGuid().ToString('N'))
$inputFolder=New-Item -ItemType Directory -Path (Join-Path $d 'input')
foreach($name in 'DSC_4301.NEF','DSC_4345.NEF'){Copy-Item -LiteralPath (Join-Path $Source $name) -Destination $inputFolder}
$raw=Join-Path $inputFolder 'DSC_4301.NEF'
$recipe=Join-Path $inputFolder 'NefKon Edits\DSC_4301.NEF.toml'
$out=Join-Path $inputFolder 'NefKon Exports'
$log=Join-Path $d 'acceptance.txt'
function note($s){ $s | Tee-Object -FilePath $log -Append }
function controls {
 $script:proc.Refresh()
 $r=[Windows.Automation.AutomationElement]::FromHandle($script:proc.MainWindowHandle)
 $r.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
}
function find($name){ @(controls|Where-Object {$_.Current.Name -eq $name})[0] }
function waitfor([scriptblock]$check,[string]$message){
 $until=(Get-Date).AddSeconds(60)
 while((Get-Date) -lt $until){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 300}
 throw "Timeout: $message"
}
function startapp {
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --engine=auto --settings-dir "'+(Join-Path $d 'settings')+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 waitfor { $script:proc.Refresh();$script:proc.MainWindowHandle -and (find '高级设定') } 'NefKon window';click '高级设定'
 waitfor { controls |Where-Object {$_.Current.Name -like 'RAW 显影*rust*no alternate provider registered*'} } 'explicit Rust fallback in auto mode'
}
function stopapp { if($script:proc -and !$script:proc.HasExited){[void]$script:proc.CloseMainWindow();if(!$script:proc.WaitForExit(10000)){throw 'Test window did not close; no other process was touched'}} }
function click($name){
 $n=find $name;if(!$n){throw "Missing button: $name"};$obj=$null
 if($n.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$obj)){$obj.Invoke()}
 elseif($n.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$obj)){$obj.Toggle()}
 elseif($n.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$obj)){$obj.Select()}
 else{throw "No activation pattern: $name / $($n.Current.ControlType.ProgrammaticName)"}
 Start-Sleep -Milliseconds 350
}
function toggle($name){
 $n=find $name;$n.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Toggle();Start-Sleep -Milliseconds 350
}
function slider($name,$v){
 $z=@(controls|Where-Object {$_.Current.ControlType.ProgrammaticName -eq 'ControlType.Slider' -and $_.Current.Name -eq $name})
 if($name -eq ''){$el=$z[-1]}else{$el=$z[0]}
 $el.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue($v);Start-Sleep -Milliseconds 800
}
try {
 startapp
 click '⚙';waitfor {find '显示相机记录的对焦区域'} 'documented AF region';click '⚙'
 slider 'EV' 1
 click '3★'
 click '选择颜色标签';click '标签 1 红色'
 waitfor { $t=Get-Content $recipe -Raw; $t -match 'rating = 3' -and $t -match 'ev = 1.0' -and $t -match 'label = 1' } 'three independent recipe fields'
 stopapp;startapp
 waitfor {find '+1.00 EV'} 'reopened +1 EV'
 note 'PASS: desktop automatic engine mode explicitly fell back to Rust.'
 note 'PASS: real window saved +1 EV, 3 stars, red label; reopened with saved exposure.'
 click '固定对比';waitfor {find '退出对比'} 'reference pinned'
 slider 'EV' 0.5;click '撤销 Ctrl+Z';waitfor {find '+1.00 EV'} 'undo';click '重做 Ctrl+Y';waitfor {find '+0.50 EV'} 'redo'
 waitfor {controls|Where-Object {$_.Current.Name -like '参考 · DSC_4301*'}} 'frozen image caption'
 click '退出对比'
 note 'PASS: pin current preview, compare with edit, undo/redo and return.'
 click 'JPEG';waitfor {controls|Where-Object {$_.Current.Name -match '已导出 .*\.jpg'}} 'full JPEG'
 $jpeg=Join-Path $out 'DSC_4301_+0.50EV.jpg'; $im=[Drawing.Image]::FromFile($jpeg);try{if($im.Width -ne 5568 -or $im.Height -ne 3712){throw 'unexpected full-size JPEG'}}finally{$im.Dispose()}
 toggle '长边最多 2000 像素';click 'TIFF 16 位';waitfor {controls|Where-Object {$_.Current.Name -match '已导出 .*\.tif'}} '2000px TIFF'
 $tif=Join-Path $out 'DSC_4301_+0.50EV.tif';$desc=& $lab inspect $tif;if($LASTEXITCODE -ne 0 -or $desc -notmatch 'RGB16 2000x1333 orientation=NoTransforms compression=5 ICC=[1-9]'){throw "unexpected: $desc"};note "PASS: JPEG 5568x3712; $desc"
 click '白平衡';slider '冷 / 暖' 35;click 'RGB / 分通道曲线';slider '曲线中点' 20;click '裁剪';slider '左' 10;slider '上' 20
 toggle '长边最多 2000 像素';click 'TIFF 16 位';waitfor {controls|Where-Object {$_.Current.Name -match '已导出 .*_2\.tif'}} 'cropped TIFF'
 $desc=& $lab inspect (Join-Path $out 'DSC_4301_+0.50EV_2.tif');if($LASTEXITCODE -ne 0 -or $desc -notmatch 'RGB16 5012x2970'){throw "unexpected: $desc"};note "PASS: original-size cropped export; $desc"
 click '取消裁剪';click '亮度与色彩';slider '阴影' 25;slider '高光' -25;slider '对比度' 20;slider '饱和度' -100
 waitfor { $t=Get-Content $recipe -Raw; $t -match 'saturation = -1.0' -and $t -match 'shadows = 0.25' } 'new independently saved controls'
 click '批量导出与复制调整';click '批量 JPEG'
 waitfor {controls|Where-Object {$_.Current.Name -like '批量结束：成功 2，失败 0*'}} 'filtered batch'
 if(!(Test-Path (Join-Path $out 'DSC_4301_+0.50EV_2.jpg')) -or !(Test-Path (Join-Path $out 'DSC_4345_+0.00EV.jpg'))){throw 'missing batch products'}
 note 'PASS: independent tone controls saved; two-file batch completed, with engine reported and existing exports retained.'
 # Simulate temporary loss of the second source in the disposable copy.
 $second=Join-Path $inputFolder 'DSC_4345.NEF'
 $offline=Join-Path $d 'offline.NEF'
 $countBefore=@(Get-ChildItem -LiteralPath $out -Filter '*.jpg').Count
 Move-Item -LiteralPath $second -Destination $offline
 try{
  click '批量 JPEG'
  waitfor {find '重试未完成项'} 'pending batch after partial failure'
  if(@(Get-ChildItem -LiteralPath $out -Filter '*.jpg').Count -ne ($countBefore+1)){throw 'expected one successful item'}
 }finally{Move-Item -LiteralPath $offline -Destination $second}
 click '重试未完成项'
 waitfor {controls|Where-Object {$_.Current.Name -like '批量结束：成功 1，失败 0*'}} 'retry just failed photo'
 if(@(Get-ChildItem -LiteralPath $out -Filter '*.jpg').Count -ne ($countBefore+2) -or !(Test-Path (Join-Path $out 'DSC_4345_+0.00EV_2.jpg'))){throw 'wrong retry set'}
 note 'PASS: retry after temporary source removal delivered just the failed file.'
 foreach($name in 'DSC_4301.NEF','DSC_4345.NEF'){
  $a=(Get-FileHash -LiteralPath (Join-Path $Source $name)).Hash;$b=(Get-FileHash -LiteralPath (Join-Path $inputFolder $name)).Hash
  if($a -ne $b){throw "Input differs: $name"};note "PASS: $name unchanged $a"
 }
} finally {stopapp; Write-Output "Test folder retained: $d"}
