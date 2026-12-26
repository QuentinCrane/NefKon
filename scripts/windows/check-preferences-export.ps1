[CmdletBinding()]
param([string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-preference-output'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
$workspace=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$exe=(Resolve-Path (Join-Path $workspace 'target\release\nefkon.exe')).Path
$root=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$src=New-Item -ItemType Directory (Join-Path $root 'source')
$dst=New-Item -ItemType Directory (Join-Path $root 'destination')
$nested=New-Item -ItemType Directory (Join-Path $src '100NIKON')
function pic($p,$color){$bmp=[Drawing.Bitmap]::new(4000,3000);$g=[Drawing.Graphics]::FromImage($bmp);try{$g.Clear($color);$bmp.Save($p,[Drawing.Imaging.ImageFormat]::Jpeg)}finally{$g.Dispose();$bmp.Dispose()}}
$src1=Join-Path $src 'a.jpg';$src2=Join-Path $src 'b.jpg';$src3=Join-Path $nested 'c.jpg';$existing=Join-Path $dst 'a.jpg'
pic $src1 ([Drawing.Color]::RoyalBlue);pic $src2 ([Drawing.Color]::DarkOrange);pic $src3 ([Drawing.Color]::DarkGreen);pic $existing ([Drawing.Color]::Wheat)
$sourceHash=(Get-FileHash $src1).Hash;$existingHash=(Get-FileHash $existing).Hash
$log=Join-Path $root 'preferences-output.txt'
function note($s){$s|Tee-Object -FilePath $log -Append}
function elems{$script:proc.Refresh();$w=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle);$w.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
function find($n){@(elems|Where-Object{$_.Current.Name-eq$n})[0]}
function matching($p){@(elems|Where-Object{$_.Current.Name-like$p})}
function waitfor([scriptblock]$check,[string]$label){$end=(Get-Date).AddSeconds(45);while((Get-Date)-lt$end){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 250};throw "Timeout: $label"}
function click($n){Write-Host "Click: $n";$e=find $n;if(!$e){throw "Missing $n"};$p=$null;if($e.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$p)){$p.Invoke()}elseif($e.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$p)){$p.Select()}elseif($e.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$p)){$p.Toggle()}else{throw "No action $n / $($e.Current.ControlType.ProgrammaticName)"};Start-Sleep -Milliseconds 300}
function txt($n,$value){Write-Host "Set: $n";$e=@(elems|Where-Object{$_.Current.Name-eq$n-and$_.Current.ControlType.ProgrammaticName-eq"ControlType.Edit"})[0];if(!$e){throw "Missing text input $n"};$e.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($value);Start-Sleep -Milliseconds 250}
$settings=Join-Path $root 'settings'
function startapp{$script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+$settings+'" "'+$src1+'"') -WindowStyle Hidden -PassThru;waitfor {find '导出'} 'workspace'}
function stopapp{if(!$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)}}
try{
 startapp
 click '编辑(E)';click '选项 Ctrl+K';waitfor {find '保存焦点显示'} 'preferences'
 $initial=(find '保存焦点显示').GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Current.ToggleState.ToString()
 $wanted=if($initial -eq 'On'){'Off'}else{'On'}
 $saved=if($wanted -eq 'On'){'true'}else{'false'}
 click '保存焦点显示';click '保存独立设置';waitfor {matching '已保存独立设置*'} 'save'
 $config=Join-Path $settings 'preferences.toml';if((Get-Content $config -Raw)-notmatch "(?m)^show_focus = $saved\s*$"){throw 'preference not persisted'}
 stopapp;startapp
 click '编辑(E)';click '选项 Ctrl+K';waitfor {find '保存焦点显示'} 'preferences restarted'
 if((find '保存焦点显示').GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Current.ToggleState.ToString()-ne$wanted){throw 'preference restart mismatch'}
 note 'PASS: isolated independent settings persist over real application restart.'
 stopapp;startapp
 click '导出';waitfor {find '高级导出目标'} 'advanced export window'
 click 'TIFF 8 位';click 'LZW 压缩';click '限制短边'
 txt '高级导出目标' $dst.FullName;txt '高级导出前缀' 'Test_'
 click '开始高级导出';waitfor {matching '高级导出完成：1 张，失败 0 张*'} 'export file'
 $output=Join-Path $dst 'Test_a_export.tif';if(!(Test-Path $output)){throw 'missing TIFF8'}
 $py=Join-Path $HOME 'anaconda3\python.exe'
 & $py -c "from PIL import Image;import sys;im=Image.open(sys.argv[1]);assert im.size==(2667,2000), im.size;assert im.mode=='RGB';assert im.tag_v2[259]==1;assert im.tag_v2[258]==(8,8,8);print(im.size,im.mode,im.tag_v2[259],im.tag_v2[258])" $output
 if($LASTEXITCODE-ne0){throw 'TIFF8 bit/size/compression mismatch'}
 if((Get-FileHash $src1).Hash-ne$sourceHash){throw 'source changed'}
 note 'PASS: actual advanced output path/prefix and short-edge TIFF8 uncompressed; source unchanged.'
}finally{if($script:proc){stopapp};Write-Output "Preferences/output test folder: $($root.FullName)"}
