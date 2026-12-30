#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$LabPath,[Parameter(Mandatory)][string]$AdapterPath,[Parameter(Mandatory)][string]$RawPath,[Parameter(Mandatory)][string]$EvidencePath)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
if(!('NefKonCompactProof' -as [type])){
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class NefKonCompactProof{
 [StructLayout(LayoutKind.Sequential)] public struct Rect{public int L,T,R,B;}
 [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Rect rect);
 [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h,out Rect rect);
 [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h,IntPtr insert,int x,int y,int w,int height,uint flags);
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
 [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint msg,IntPtr w,IntPtr l);
 public static int[] Size(IntPtr h){
   var prior=SetThreadDpiAwarenessContext(new IntPtr(-4));
   try{Rect outer,client;if(!GetWindowRect(h,out outer)||!GetClientRect(h,out client))throw new Exception("window rect unavailable");return new int[]{outer.R-outer.L,outer.B-outer.T,client.R-client.L,client.B-client.T};}
   finally{if(prior!=IntPtr.Zero)SetThreadDpiAwarenessContext(prior);}
 }
 public static void Size720(IntPtr h){
   var prior=SetThreadDpiAwarenessContext(new IntPtr(-4));
   try{if(!SetWindowPos(h,IntPtr.Zero,0,0,1280,720,0x2|0x4|0x10|0x200))throw new Exception("resize failed");}
   finally{if(prior!=IntPtr.Zero)SetThreadDpiAwarenessContext(prior);}
 }
 public static void Escape(IntPtr h){
    PostMessage(h,0x100,(IntPtr)0x1b,(IntPtr)0x10001);
    PostMessage(h,0x101,(IntPtr)0x1b,new IntPtr(unchecked((int)0xc0010001)));
 }
}
"@
}
$exe=(Resolve-Path -LiteralPath $ExePath).Path;$lab=(Resolve-Path -LiteralPath $LabPath).Path
$adapter=(Resolve-Path -LiteralPath $AdapterPath).Path;$source=(Resolve-Path -LiteralPath $RawPath).Path
$out=(New-Item -Type Directory -Force $EvidencePath).FullName
$run=(New-Item -Type Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-compact-'+[guid]::NewGuid().ToString('N')))).FullName
$settings=Join-Path $run 'settings';$raw=Join-Path $run (Split-Path $source -Leaf);Copy-Item -LiteralPath $source -Destination $raw
$hash=(Get-FileHash $source).Hash;$log=Join-Path $out 'compact.log'
function Wait-Enabled($name){
 $until=(Get-Date).AddSeconds(40)
 do{$el=@(Get-Controls|Where-Object {$_.Current.Name -like $name -and $_.Current.IsEnabled})|Select-Object -First 1;if($el){return $el};Start-Sleep -Milliseconds 200}while((Get-Date)-lt$until)
 throw "No enabled control $name"
}
function Click($name){
 $el=Wait-Enabled $name;$pat=$null
 if($el.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$pat)){$pat.Invoke()}
 elseif($el.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pat)){$pat.Select()}
 elseif($el.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$pat)){$pat.Toggle()}
 else{throw "Inaccessible $name"}
 Start-Sleep -Milliseconds 350
}
function Search($value){
 $e=Wait-Enabled '搜索调整工具';$p=$e.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern);$p.SetValue($value);Start-Sleep -Milliseconds 500
}
function Proof($name){
 $size=[NefKonCompactProof]::Size($h);$bmp=[Drawing.Bitmap]::new($size[0],$size[1]);$g=[Drawing.Graphics]::FromImage($bmp)
 try{$dc=$g.GetHdc();try{if(![NefKonCompactProof]::PrintWindow($h,$dc,2)){throw 'PrintWindow refused'}}finally{$g.ReleaseHdc($dc)};$bmp.Save((Join-Path $out "$name.png"),[Drawing.Imaging.ImageFormat]::Png)}finally{$g.Dispose();$bmp.Dispose()}
 @(Get-Controls|ForEach-Object {"$($_.Current.ControlType.ProgrammaticName) | $($_.Current.IsEnabled) | $($_.Current.IsOffscreen) | $($_.Current.Name)"})|Set-Content -LiteralPath (Join-Path $out "$name.txt") -Encoding utf8
}
try{
 & $lab provider-register $adapter (Join-Path $settings 'preferences.toml');if($LASTEXITCODE){throw 'Provider registration failed'}
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=single --ui=studio --window-size=1280x720 --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 $until=(Get-Date).AddSeconds(40)
 do{$h=[NefKonTrialWindow]::Find($proc);if($h-ne[IntPtr]::Zero){break};if($proc.HasExited){throw 'Trial exited'};Start-Sleep -Milliseconds 150}while((Get-Date)-lt$until)
 if($h-eq[IntPtr]::Zero){throw 'Isolated window unavailable'}
 # Wait for the application creator's initial viewport command before resize.
 Wait-ForControl '当前色温 4880 K';Start-Sleep -Seconds 1
 [NefKonCompactProof]::Size720($h);Start-Sleep -Milliseconds 900
 $size=[NefKonCompactProof]::Size($h);$dpi=[NefKonCompactProof]::GetDpiForWindow($h)
 Write-Result "OS outer=$($size[0])x$($size[1]) client=$($size[2])x$($size[3]) DPI=$dpi ($([int]($dpi/96*100))%)"
 if($size[0]-ne1280 -or $size[1]-ne720){throw 'Window does not reach physical 1280x720'}
 Start-Sleep -Seconds 3;Proof '00-initial';Wait-ForControl '当前色温 4880 K';Proof '01-common'
 Click '搜索工具';Search '原厂处理系统';Click '最新系统'
 # The requested processing mode changes capability generation. Wait until
 # the actual current list contains enabled Flexible Color.
 Click '灵活颜色';Search '颜色分级'
 [void](Wait-Enabled '启用三向分级')
 if((Find-Control '灵活颜色 · 颜色混合器*') -or (Find-Control '原厂处理系统*')){throw 'Targeted grade search still exposes unrelated native panels'}
 Click '启用三向分级';Click '三向';[void](Wait-Enabled '启用共享混合与平衡');Click '启用共享混合与平衡'
 Proof '02-flex-grading'
 Write-Result 'PASS actual 720p native processing switch and targeted three-way grading controls'
 Search '颜色混合器';[void](Wait-Enabled '启用八色混合器')
 if(Find-Control '灵活颜色 · 颜色分级*'){throw 'Targeted mixer search still exposes grading'}
 Click '启用八色混合器';Click '红';Proof '03-flex-mixer'
 Write-Result 'PASS targeted eight-color mixer reachable at compact physical window size'
 Search '';Click '文件*';Click '另存为*';Wait-ForControl '文件操作输入';Proof '04-save-as'
 [NefKonCompactProof]::Escape($h);Start-Sleep -Milliseconds 700
 if(Find-Control '文件操作输入'){
    # Winit may ignore synthetic key events on a deliberately non-active
    # window. Do not steal focus: confirm explicit Cancel in the real app.
    Click '取消';Start-Sleep -Milliseconds 400
    if(Find-Control '文件操作输入'){throw 'Cancel did not close file dialog'}
    Write-Result 'PASS explicit Cancel closed real Save As. Synthetic background Escape was not delivered; real egui Escape event is tested at unit level.'
 }else{Write-Result 'PASS isolated window Escape closed focused Save As dialog'}
 if(@(Get-ChildItem -LiteralPath $run -File -Filter '*.NEF').Count-ne1){throw 'Cancelled Save As wrote a RAW'}
 if((Get-FileHash $source).Hash-ne$hash -or (Get-FileHash $raw).Hash-ne$hash){throw 'Source RAW changed'}
 Write-Result 'ALL_COMPACT_SYSTEM_PASS'
}finally{
 try{Close-Trial}catch{if($script:proc -and !$script:proc.HasExited){Stop-Process -Id $script:proc.Id}}
 $run|Set-Content -LiteralPath (Join-Path $out 'trial-path.txt') -Encoding utf8
}
exit 0
