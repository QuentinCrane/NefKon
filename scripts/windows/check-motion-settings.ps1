#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[ValidateSet('Settings','Film','Page')][string]$Scenario='Settings')
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-r12-motion-'+$Scenario+'-'+[guid]::NewGuid().ToString('N')))
$settings="$run\settings";$log="$run\results.txt"
$capture=New-Item -ItemType Directory "$run\frames"
$source=(Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..\target\Adobe-Reference\inputs\DKAMERA_Z30_ISO6400.NEF')).Path
$raw=Join-Path $run 'public.NEF';Copy-Item -LiteralPath $source -Destination $raw
$sha=(Get-FileHash -LiteralPath $raw).Hash
$env:NEFKON_MOTION_CAPTURE_DIR=$capture.FullName
$env:NEFKON_MOTION_CAPTURE_LABEL=switch($Scenario){'Settings'{'settings-page'} 'Film'{'film-side'} 'Page'{'workspace-page'}}
function Find-Action([string]$name){
 foreach($el in @(Get-Controls|Where-Object {$_.Current.Name -like $name -and $_.Current.IsEnabled})){
  foreach($type in @([Windows.Automation.TogglePattern]::Pattern,[Windows.Automation.InvokePattern]::Pattern,[Windows.Automation.SelectionItemPattern]::Pattern)){
   $p=$null;if($el.TryGetCurrentPattern($type,[ref]$p)){return @{element=$el;pattern=$p;type=$type}}
  }
 };return $null
}
function Click-Action([string]$name,[int]$delay=450){
 $deadline=(Get-Date).AddSeconds(30);do{$a=Find-Action $name;if($a){break};Start-Sleep -Milliseconds 100}while((Get-Date)-lt$deadline)
 if(!$a){throw "No active control: $name; controls: $(@(Get-Controls|ForEach-Object {$_.Current.Name}) -join ', ')"}
 switch($a.type.Id){([Windows.Automation.InvokePattern]::Pattern.Id){$a.pattern.Invoke()} ([Windows.Automation.TogglePattern]::Pattern.Id){$a.pattern.Toggle()} ([Windows.Automation.SelectionItemPattern]::Pattern.Id){$a.pattern.Select()} default{throw 'Unsupported action'}}
 Start-Sleep -Milliseconds $delay
}
function Is-On([string]$name){ foreach($el in @(Get-Controls|Where-Object {$_.Current.Name -eq $name -and $_.Current.IsEnabled})){ $p=$null; if($el.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$p)){return $p.Current.ToggleState.ToString() -eq 'On'} }; throw "No toggle $name" }
function Start-App { $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru;Wait-ForControl 'RAW 显影*' }
function Open-Settings { Click-Action '编辑*';Click-Action '选项*';Wait-ForControl '界面与辅助功能';Start-Sleep -Milliseconds 400 }
function Require-Frames {Start-Sleep -Milliseconds 1200;$all=@(Get-ChildItem -LiteralPath $capture -File -Filter '*.png');$middle=@($all|Where-Object Name -match '-middle-');$finished=@($all|Where-Object Name -match '-settled-');if(!$middle.Count -or !$finished.Count){throw "No real mid/settled screenshots: $($all.Name -join ', ')"};Write-Result "PASS actual application-rendered finite intermediate/settled screenshots ($($all.Count))"}
try {
 Start-App
 switch($Scenario){
 'Settings' {
  Open-Settings
  Click-Action '界面与辅助功能';Wait-ForControl '减少界面动态效果'
  Click-Action '工作区';Wait-ForControl '胶片栏'
  Click-Action '照片查看';Wait-ForControl '焦点显示';$focusBefore=Is-On '焦点显示';Click-Action '焦点显示'
  Click-Action '处理与元数据';Wait-ForControl '更改记录保存方式';Wait-ForControl '管理 XMP / IPTC 预设'
  Require-Frames
  Click-Action '界面与辅助功能';if(!(Is-On '减少界面动态效果')){Click-Action '减少界面动态效果'}
  Start-Sleep -Milliseconds 500;$count=@(Get-ChildItem -LiteralPath $capture -Filter '*.png').Count
  Click-Action '工作区';Click-Action '照片查看';Click-Action '保存设置';Start-Sleep -Milliseconds 400
  if(@(Get-ChildItem -LiteralPath $capture -Filter '*.png').Count-ne$count){throw 'Unexpected animated frame after reduce motion enabled'}
  $config=Join-Path $settings 'preferences.toml';$want=if($focusBefore){'false'}else{'true'};if((Get-Content -LiteralPath $config -Raw)-notmatch "(?m)^show_focus = $want\s*$"){throw 'Focus preference not saved'}
  if((Get-Content -LiteralPath $config -Raw)-notmatch '(?m)^reduced_motion = true\s*$'){throw 'Reduce motion not saved'}
  Write-Result 'PASS all four categories, immediate reduced motion, explicit saved viewer preference.'
  Close-Trial; $reducedFrames=New-Item -ItemType Directory "$run\frames-reduced"; $env:NEFKON_MOTION_CAPTURE_DIR=$reducedFrames.FullName; Start-App;Open-Settings;Click-Action '界面与辅助功能';if(!(Is-On '减少界面动态效果')){throw 'Reduced motion did not persist after restart'}
  Click-Action '照片查看';if((Is-On '焦点显示')-eq$focusBefore){throw 'Viewer setting did not persist after restart'}; Click-Action '工作区'; Click-Action '处理与元数据'; Start-Sleep -Milliseconds 300; if(@(Get-ChildItem -LiteralPath $reducedFrames -Filter '*.png').Count){throw 'Reduced-motion restart unexpectedly produced animated intermediate frames'}
  Click-Action '恢复默认';if((Get-Content -LiteralPath $config -Raw)-notmatch '(?m)^reduced_motion = false\s*$'){throw 'Reset not written'}
  Write-Result 'PASS both preferences survived restart; reset persisted default.'
 }
 'Film' {
  # Reference layout has a clearly labelled filmstrip toggle in the viewer toolbar.
  Click-Action '胶片' 500
  Click-Action '胶片' 500
  Require-Frames
 }
 'Page' {
  Click-Action '缩略图网格' 500
  Click-Action '图像查看器' 500
  Require-Frames
 }
 }
 if((Get-FileHash -LiteralPath $raw).Hash-ne$sha -or (Get-FileHash -LiteralPath $source).Hash-ne$sha){throw 'Input changed'}
 Write-Result 'PASS original public input and trial copy unchanged.'
}catch{Write-Result ("FAIL: "+$_);throw}finally{
 try{Close-Trial}catch{Write-Warning $_;if($script:proc -and !$script:proc.HasExited){Stop-Process -Id $script:proc.Id}}
 Remove-Item Env:NEFKON_MOTION_CAPTURE_DIR -ErrorAction SilentlyContinue
 Remove-Item Env:NEFKON_MOTION_CAPTURE_LABEL -ErrorAction SilentlyContinue
 Write-Host "Evidence: $run"
}