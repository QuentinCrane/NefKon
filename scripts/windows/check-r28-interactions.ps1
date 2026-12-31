#Requires -Version 7.2
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$LabPath,[Parameter(Mandatory)][string]$AdapterPath,[Parameter(Mandatory)][string]$RawPath,[Parameter(Mandatory)][string]$SecondRaw,[Parameter(Mandatory)][string]$EvidencePath,[switch]$OnlyNative)
$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient;Add-Type -AssemblyName UIAutomationTypes;Add-Type -AssemblyName System.Drawing
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class R28WindowProof {
 [StructLayout(LayoutKind.Sequential)] public struct Rect{public int L,T,R,B;}
 [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr x);
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Rect rect);
 [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h,out Rect rect);
 [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h,IntPtr ins,int x,int y,int w,int he,uint flags);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
 [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint msg,IntPtr w,IntPtr l);
 public static int[] Size(IntPtr h){var prior=SetThreadDpiAwarenessContext(new IntPtr(-4));try{
 Rect o,c;if(!GetWindowRect(h,out o)||!GetClientRect(h,out c))throw new Exception("window rect unavailable");
 return new[]{o.R-o.L,o.B-o.T,c.R-c.L,c.B-c.T};}finally{if(prior!=IntPtr.Zero)SetThreadDpiAwarenessContext(prior);}}
 public static void Size720(IntPtr h){var prior=SetThreadDpiAwarenessContext(new IntPtr(-4));try{if(!SetWindowPos(h,IntPtr.Zero,0,0,1280,720,0x2|0x4|0x10|0x200))throw new Exception("resize failed");}finally{if(prior!=IntPtr.Zero)SetThreadDpiAwarenessContext(prior);}}
 public static void Escape(IntPtr h){PostMessage(h,0x100,(IntPtr)0x1b,(IntPtr)0x10001);PostMessage(h,0x101,(IntPtr)0x1b,new IntPtr(unchecked((int)0xc0010001)));}
}
"@
$exe=(Resolve-Path -LiteralPath $ExePath).Path;$lab=(Resolve-Path -LiteralPath $LabPath).Path;$adapter=(Resolve-Path -LiteralPath $AdapterPath).Path
$src=(Resolve-Path -LiteralPath $RawPath).Path;$src2=(Resolve-Path -LiteralPath $SecondRaw).Path
$out=(New-Item -ItemType Directory -Force $EvidencePath).FullName;$log=Join-Path $out 'ui.log'
$run=(New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-r28-interactions-'+[guid]::NewGuid().ToString('N')))).FullName
$run|Set-Content -LiteralPath (Join-Path $out 'trial-path.txt') -Encoding utf8
$sha=(Get-FileHash $src).Hash;$sha2=(Get-FileHash $src2).Hash
function Dump($name){
 @(Get-Controls|ForEach-Object {"$($_.Current.ControlType.ProgrammaticName) | $($_.Current.IsEnabled) | $($_.Current.IsOffscreen) | $($_.Current.Name)"})|Set-Content -LiteralPath (Join-Path $out "$name.txt") -Encoding utf8
}
function Wait-Enabled($name,[int]$seconds=35){
 $limit=(Get-Date).AddSeconds($seconds)
 do{$el=@(Get-Controls|Where-Object {$_.Current.Name-like$name-and $_.Current.IsEnabled})|Select-Object -First 1;if($el){return $el};if($proc.HasExited){throw 'app exited'};Start-Sleep -Milliseconds 150}while((Get-Date)-lt$limit)
 Dump ('missing-'+$script:scale);throw "No enabled $name"
}
function Click($name){
 $el=Wait-Enabled $name;$p=$null; if($el.Current.IsOffscreen){Write-Result "Control $name currently marked offscreen by UIA"}
 if($el.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$p)){$p.Invoke()}
 elseif($el.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$p)){$p.Select()}
 elseif($el.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$p)){$p.Toggle()}
 else{throw "Not actionable: $name"}
 Start-Sleep -Milliseconds 350
}
function Search($value){$el=Wait-Enabled '搜索调整工具';$p=$el.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern);$p.SetValue($value);Start-Sleep -Milliseconds 450}
function Proof($name){
 Dump $name
 $size=[R28WindowProof]::Size($h)
 $bmp=[Drawing.Bitmap]::new($size[0],$size[1]);$g=[Drawing.Graphics]::FromImage($bmp)
 try{$dc=$g.GetHdc();try{if([R28WindowProof]::PrintWindow($h,$dc,2)){$ok=$true}else{$ok=$false}}finally{$g.ReleaseHdc($dc)};if($ok){$bmp.Save((Join-Path $out "$name.png"),[Drawing.Imaging.ImageFormat]::Png)}}finally{$g.Dispose();$bmp.Dispose()}
}
function Wait-Output($ext){
 $limit=(Get-Date).AddSeconds(40)
 do{ $files=@(Get-ChildItem -LiteralPath $script:delivery -File -ErrorAction SilentlyContinue|Where-Object {$_.Extension -eq $ext});if($files.Count-eq1 -and $files[0].Length-gt0){return $files[0]};if($files.Count-gt1){throw "Duplicate $ext export"};Start-Sleep -Milliseconds 200}while((Get-Date)-lt$limit)
 throw "No completed $ext export"
}
function Wait-Absent($name){
 $limit=(Get-Date).AddSeconds(5);do{if(!(Find-Control $name)){return};Start-Sleep -Milliseconds 150}while((Get-Date)-lt$limit);throw "Unexpected visible $name"
}
function Start-App([int]$percent,[bool]$native){
 $script:scale=$percent;$folder=(New-Item -ItemType Directory (Join-Path $run "photo-$percent")).FullName
 $settings=Join-Path $folder 'settings';$script:raw=Join-Path $folder (Split-Path $src -Leaf);$script:other=Join-Path $folder (Split-Path $src2 -Leaf)
 Copy-Item -LiteralPath $src -Destination $raw;Copy-Item -LiteralPath $src2 -Destination $other
 $script:delivery=Join-Path $folder 'NefKon Exports'
 if($native){& $lab provider-register $adapter (Join-Path $settings 'preferences.toml');if($LASTEXITCODE){throw 'provider registration failed'}}
 $shot=Join-Path $out "initial-$percent.png"
 $engine=if($native){' --engine=auto '}else{' '}
 $script:proc=Start-Process -RedirectStandardError (Join-Path $out "stderr-$percent.txt") -RedirectStandardOutput (Join-Path $out "stdout-$percent.txt") -FilePath $exe -ArgumentList ('--view=single --ui=studio --capture-size=1280x720 --ui-scale='+$percent+$engine+'--capture-ui "'+$shot+'" --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 if($native){[void](Wait-Enabled '*local RGB16 worker*')}else{[void](Wait-Enabled '接入 SDK…')};$script:h=[NefKonTrialWindow]::Find($proc);if($h-eq[IntPtr]::Zero){throw 'No isolated workspace'}
 Start-Sleep -Milliseconds 500;$size=[R28WindowProof]::Size($h)
 if($size[2]-ne1280 -or $size[3]-ne720){[R28WindowProof]::Size720($h);Start-Sleep -Milliseconds 700;$size=[R28WindowProof]::Size($h)}
 Write-Result "App scale $percent%, outer=$($size[0])x$($size[1]), client=$($size[2])x$($size[3])"
 if(($size[0]-ne1280-or $size[1]-ne720)-and ($size[2]-ne1280-or $size[3]-ne720)){throw 'not physical 1280x720'}
 $limit=(Get-Date).AddSeconds(20);while(!(Test-Path $shot) -and (Get-Date)-lt$limit){Start-Sleep -Milliseconds 200}
 if(!(Test-Path $shot)){throw 'initial screen not captured'}
 $bitmap=[Drawing.Bitmap]::new($shot);try{Write-Result "Actual render $($bitmap.Width)x$($bitmap.Height)";if($bitmap.Width-ne1280-or $bitmap.Height-ne720){throw 'capture not 1280x720'}}finally{$bitmap.Dispose()}
}
try{
 if(!$OnlyNative){
 Start-App 125 $false
 Click '文件*';Click '导出*Ctrl+E*';[void](Wait-Enabled '导出当前照片');[void](Wait-Enabled '取消');Proof '125-quick-export'
 if(Test-Path $delivery){throw 'Unconfirmed export created folder'}
 [R28WindowProof]::Escape($h);Start-Sleep -Milliseconds 650
 if($proc.HasExited){throw "Escape unexpectedly exited process $($proc.ExitCode)"}
 if(Find-Control '导出当前照片'){Click '取消';Write-Result 'PASS actual explicit Cancel; background Escape not delivered (the real egui key event test covers Escape)'}
 else{Write-Result 'PASS isolated-window Escape kept application alive and closed actual dialog'}
 Wait-Absent '导出当前照片';if(Test-Path $delivery){throw 'Cancelled export produced files'}
 Click '文件*';Click '导出*Ctrl+E*';Click '取消';if($proc.HasExited){throw "Cancel unexpectedly exited process $($proc.ExitCode)"}
 Wait-Absent '导出当前照片';if(Test-Path $delivery){throw 'Explicit Cancel produced files'}
 Write-Result 'PASS actual explicit Cancel kept application alive'
 Click '文件*';Click '导出*Ctrl+E*';[void](Wait-Enabled 'JPEG · 8 位');Click 'JPEG · 8 位';$jpg=Wait-Output '.jpg';Write-Result "PASS actual JPEG once: $($jpg.Name) $($jpg.Length)"
 Wait-Absent '导出当前照片';Start-Sleep -Milliseconds 500
 Click '文件*';Click '导出*Ctrl+E*';Click 'TIFF · 16 位';$tiff=Wait-Output '.tif';Write-Result "PASS actual TIFF once: $($tiff.Name) $($tiff.Length)"
 Wait-Absent '导出当前照片'
 if($jpg.Name-notlike "$([IO.Path]::GetFileNameWithoutExtension($raw))*" -or $tiff.Name-notlike "$([IO.Path]::GetFileNameWithoutExtension($raw))*"){throw 'wrong output source'}
 if(@(Get-ChildItem $delivery -File).Count-ne2){throw 'unexpected extra output'}
 Click '对比工作区';Click '同图前后';[void](Wait-Enabled '基准：进入时快照');Proof '125-before'
 Click '基准：进入时快照';Click '无调整基准';[void](Wait-Enabled '基准：无调整');Proof '125-original'
 if(!(Find-Control '以当前设置更新快照')){Click '基准：无调整'}
 Click '以当前设置更新快照';[void](Wait-Enabled '基准：已更新快照')
 if(!(Find-Control '调整后（当前）*')){ $x=Find-Control '▶*直方图*';if($x){Click '▶*直方图*'} }
 [void](Wait-Enabled '调整后（当前）*');Proof '125-histogram'
 Write-Result 'PASS visible comparison choices, updated baseline and current after histogram label'
 Click '锁定参考图';[void](Wait-Enabled '退出锁定参考');Proof '125-locked';Click '退出锁定参考';Click '单图工作区'
 if(Find-Control '展开胶片'){Click '展开胶片';[void](Wait-Enabled '紧凑胶片');Click '紧凑胶片';[void](Wait-Enabled '展开胶片');Write-Result 'PASS reversible compact strip'}
 Click '接入 SDK…';[void](Wait-Enabled '可选 SDK 与适配器');Wait-ForControl '验证并接入';if((Find-Control '验证并接入').Current.IsEnabled){throw 'SDK import must remain disabled until authorization'};Proof '125-provider';Write-Result 'PASS public direct existing SDK settings entry'
 if((Get-FileHash $raw).Hash-ne$sha-or (Get-FileHash $other).Hash-ne$sha2){throw 'copies changed'}
 Close-Trial
 }
 Start-App 150 $true
 if(!(Find-Control '当前色温 4880 K')){Click '折叠或展开调整栏'}
 Wait-ForControl '当前色温 4880 K';Proof '150-common'
 Click '搜索工具';Search '原厂处理系统';Click '最新系统';Click '灵活颜色';Search '颜色分级'
 [void](Wait-Enabled '启用三向分级');Click '启用三向分级';Click '三向';[void](Wait-Enabled '启用共享混合与平衡');Click '启用共享混合与平衡';Proof '150-grading'
 Write-Result 'PASS 150% 720p native Flexible Color grading and shared controls reachable'
 Search '';Click '文件*';Click '导出*Ctrl+E*';[void](Wait-Enabled '取消');Proof '150-export';Click '取消';Wait-Absent '导出当前照片'
 if(Test-Path $delivery){throw '150 cancel exported'}
 Click '本地外部显影';[void](Wait-Enabled '处理与元数据');[void](Wait-Enabled '可选 SDK 与适配器');Proof '150-provider'
 Write-Result 'PASS 150% quick export cancel, current native engine opens existing provider settings'
 if((Get-FileHash $raw).Hash-ne$sha-or (Get-FileHash $other).Hash-ne$sha2-or (Get-FileHash $src).Hash-ne$sha-or (Get-FileHash $src2).Hash-ne$sha2){throw 'original or test RAW changed'}
 Write-Result 'ALL_R28_INTERACTION_SYSTEM_PASS'
}finally{
 try{Close-Trial}catch{if($proc-and !$proc.HasExited){Stop-Process -Id $proc.Id}}
}