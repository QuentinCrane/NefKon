[CmdletBinding()]
param([string]$Source=(Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF'),[string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-editor-geometry'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$exe=(Resolve-Path (Join-Path $repo 'target\release\nefkon.exe')).Path
$lab=(Resolve-Path (Join-Path $repo 'target\release\nefkon-lab.exe')).Path
$d=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$raw=Join-Path $d 'DSC_4301.NEF'; Copy-Item -LiteralPath $Source -Destination $raw
$recipe=Join-Path $d 'NefKon Edits\DSC_4301.NEF.toml';$log=Join-Path $d 'editor-geometry.txt'
function note($t){$t|Tee-Object -FilePath $log -Append}
function elements{$script:proc.Refresh();$r=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle);$r.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
function find($n){@(elements|Where-Object{$_.Current.Name-eq$n})[0]}
function matching($p){@(elements|Where-Object{$_.Current.Name-like$p})}
function until([scriptblock]$check,$label){
 $end=(Get-Date).AddSeconds(70);while((Get-Date)-lt$end){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 300};throw "Timeout: $label"
}
function click($n){$el=find $n;if(!$el){throw "Missing: $n"};$a=$null;if($el.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$a)){$a.Invoke()}
 elseif($el.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$a)){$a.Toggle()}else{throw "Cannot click $n"};Start-Sleep -Milliseconds 400}
function slider($n,$v){$el=@(elements|Where-Object{$_.Current.Name-eq$n-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Slider'})[0];if(!$el){throw "Missing slider $n"};$el.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue($v);Start-Sleep -Milliseconds 750}
$script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=auto "'+$raw+'"') -WindowStyle Hidden -PassThru
try{
 until {matching 'RAW 显影*'} 'real RAW preview'
 click '高级设定'
 click '色相与色度（独立）';slider 'LCH 明度' 15;slider 'LCH 色度' 20;slider 'LCH 色相' 45
 click '人像增强（独立）';slider '肤色色域柔化' 20;slider '肤色色域色调' 10
 click '润饰画笔 / 色彩控制点';click '添加独立补丁';slider '克隆目标 X' 80;slider '克隆范围' 10
 click '透视控制';slider '水平透视' 20;slider '垂直透视' -15
 click '相机校正 / 镜头校正';slider '独立畸变校正' 20;slider '独立暗角校正' 30
 until {$s=Get-Content -Raw $recipe;$s-match 'skin_softness = 0.2' -and $s-match 'distortion = 0.2' -and $s-match 'vignette = 0.3' -and $s-match 'patches' -and $s-match 'lch'} 'geometry and retouch persisted'
 note 'PASS: independent LCh, skin-tone mask, clone patch, perspective and radial/vignette controls stored in real GUI.'
}finally{if(!$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)}}
$orig=& $lab focus $raw;$edit=& $lab focus $raw recipe
note ($orig-join [Environment]::NewLine);note ($edit-join [Environment]::NewLine)
$old=($orig|Where-Object{$_-like 'display_geometry=*'});$new=($edit|Where-Object{$_-like 'display_geometry=*'})
if($old-eq$new-or$new-notmatch 'Some'){throw 'focus geometry not transformed'}
$icc=Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm'
$out=Join-Path $d 'geometry.tif';& $lab render-recipe $raw $out $icc;if($LASTEXITCODE-ne0){throw 'render failed'}
$desc=& $lab inspect $out;if($desc-notmatch 'RGB16 5568x3712'){throw "wrong output $desc"};note $desc
if((Get-FileHash $raw).Hash-ne(Get-FileHash $Source).Hash){throw 'source modified'}
note 'PASS: real full-size RGB16 output after independent geometric retouch, recorded AF mapping transformed, source unchanged.'
Write-Output "Test directory: $($d.FullName)"
