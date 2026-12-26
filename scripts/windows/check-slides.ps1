#Requires -Version 7.2
[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),[string]$SilentTrack)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Drawing
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-slides-'+[guid]::NewGuid().ToString('N')))
$log=Join-Path $run 'results.txt'
$settings=Join-Path $run 'settings'
$src=New-Item -ItemType Directory -Path (Join-Path $run '图库')
if(!('SlideTest' -as [type])){
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class SlideTest {
 [StructLayout(LayoutKind.Sequential)] public struct Rect {public int L,T,R,B;}
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h,out Rect r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint msg,IntPtr wp,IntPtr lp);
 public static void Key(IntPtr h,int key,int scan) {
    int k=(scan<<16)|1;
    if(!PostMessage(h,256,(IntPtr)key,(IntPtr)k)||!PostMessage(h,257,(IntPtr)key,(IntPtr)(k|unchecked((int)0xc0000000)))) throw new Exception("No test input");
 }
 public static void Click(IntPtr h){
    int p=120|(120<<16);
    PostMessage(h,512,IntPtr.Zero,(IntPtr)p);
    PostMessage(h,513,(IntPtr)1,(IntPtr)p);
    PostMessage(h,514,IntPtr.Zero,(IntPtr)p);
 }
}
"@
}
function Get-SlideColor([switch]$Sides) {
 $r=New-Object SlideTest+Rect
 if(![SlideTest]::GetClientRect($proc.MainWindowHandle,[ref]$r)){throw "No trial window"}
 $bmp=[Drawing.Bitmap]::new($r.R,$r.B)
 try{
  $g=[Drawing.Graphics]::FromImage($bmp)
  try{
   $dc=$g.GetHdc()
   try{if(![SlideTest]::PrintWindow($proc.MainWindowHandle,$dc,2)){throw 'Cannot measure trial'}}finally{$g.ReleaseHdc($dc)}
  }finally{$g.Dispose()}
  if($Sides){
   $bmp.GetPixel([int]($r.R*0.3),[int]($r.B/2))
   $bmp.GetPixel([int]($r.R*0.7),[int]($r.B/2))
  }else{$bmp.GetPixel([int]($r.R/2),[int]($r.B/2))}
 }finally{$bmp.Dispose()}
}
function Assert-Slide([string]$Label){
 $until=(Get-Date).AddSeconds(8)
 while((Get-Date) -lt $until){
    if(Find-Control $Label){return}
    Start-Sleep -Milliseconds 90
 }
 $current=@(Get-Controls|ForEach-Object {$_.Current.Name}|Where-Object {$_}|Select-Object -Last 22)
 throw "Missing $Label, saw $current"
}
foreach($name in 'a.jpg','c.jpg'){
 $bmp=[Drawing.Bitmap]::new(400,240)
 $g=[Drawing.Graphics]::FromImage($bmp)
 try{
    $color=if($name -eq 'a.jpg'){[Drawing.Color]::Blue}else{[Drawing.Color]::Red}
    $g.Clear($color)
    $bmp.Save((Join-Path $src $name),[Drawing.Imaging.ImageFormat]::Jpeg)
 }finally{$g.Dispose();$bmp.Dispose()}
}
$raw=Join-Path $src 'b.NEF'
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF') -Destination $raw
$photos=Get-ChildItem $src -File|Get-FileHash
if(!$SilentTrack){
 $SilentTrack=Join-Path $run '静音 测试.wav'
 $pcm=[byte[]]::new(32044)
 [Convert]::FromHexString('52494646247D000057415645666D74201000000001000100401F0000803E00000200100064617461007D0000').CopyTo($pcm,0)
 [IO.File]::WriteAllBytes($SilentTrack,$pcm)
}
$track=(Resolve-Path -LiteralPath $SilentTrack).Path
try{
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 $deadline=(Get-Date).AddSeconds(40)
 while(!$proc.HasExited -and !$proc.MainWindowTitle -and (Get-Date) -lt $deadline){Start-Sleep -Milliseconds 250;$proc.Refresh()}
 Wait-ForControl 'RAW 显影*'
 Invoke-Control '编辑(E)'
 Invoke-Control '按文件类型选择 ⏵'
 Invoke-Control 'JPEG'
 Invoke-Control '幻灯片'
 Assert-Slide '所选照片（2 张）'
 Assert-Slide '当前筛选（3 张）'
 Invoke-Control '缩短 · 3 秒'
 Invoke-Control '添加背景音乐'
 $inputBox=Find-Control '背景音乐路径'
 $inputBox.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($track)
 Start-Sleep -Milliseconds 300
 Invoke-Control '开始幻灯片'
 Assert-Slide '第 1 / 2 张 · a.jpg'
 Assert-Slide '背景音乐播放中'
 Invoke-Control '暂停幻灯片'
 Assert-Slide '背景音乐已暂停'
 $blue=Get-SlideColor
 if($blue.B-lt 200 -or $blue.R-gt 45){throw "Blue not shown $blue"}
 Start-Sleep -Seconds 3
 Assert-Slide '第 1 / 2 张 · a.jpg'
 Invoke-Control '下一张幻灯片'
 Assert-Slide '第 2 / 2 张 · c.jpg'
 $red=Get-SlideColor
 if($red.R-lt 200 -or $red.B-gt 45){throw "Red not shown $red"}
 [SlideTest]::Key($proc.MainWindowHandle,37,0x14b)
 Assert-Slide '第 1 / 2 张 · a.jpg'
 [SlideTest]::Key($proc.MainWindowHandle,32,0x39)
 Assert-Slide '背景音乐播放中'
 Write-Result "PASS selected JPEG queue skips b.NEF. Paused beyond 3s, manual next, left and space, $([IO.Path]::GetExtension($track)) audio."
 $fade=$false
 $until=(Get-Date).AddSeconds(5)
 while((Get-Date) -lt $until){
  $sample=Get-SlideColor
  if($sample.R-gt 32 -and $sample.B-gt 32){$fade=$true;break}
  Start-Sleep -Milliseconds 45
 }
 if(!$fade){throw "No rendered intermediate color in fade, last $sample"}
 if([Math]::Abs($sample.R+$sample.B-254) -gt 7){throw "Fade dimmed at center: $sample"}
 Assert-Slide '幻灯片播放结束'
 Write-Result "PASS auto fade at center $sample. End screen reached."
 Invoke-Control '重新播放'
 Assert-Slide '第 1 / 2 张 · a.jpg'
 Invoke-Control '更改设置'
 Assert-Slide '所选照片（2 张）'
 Invoke-Control '向左推移'
 Invoke-Control '当前筛选（3 张）'
 Invoke-Control '开始幻灯片'
 Assert-Slide '第 1 / 3 张 · a.jpg'
 Invoke-Control '暂停幻灯片'
 Invoke-Control '下一张幻灯片'
 Assert-Slide '第 2 / 3 张 · b.NEF'
 if(Find-Control '无法读取这张照片'){throw 'NEF did not render'}
 [SlideTest]::Key($proc.MainWindowHandle,27,1)
 Assert-Slide '幻灯片'
 Invoke-Control '幻灯片'
 Assert-Slide '所选照片（2 张）'
 Invoke-Control '开始幻灯片'
 Assert-Slide '第 1 / 2 张 · a.jpg'
 [SlideTest]::Click($proc.MainWindowHandle)
 Assert-Slide '幻灯片'
 Write-Result 'PASS replay, change settings, all visible incl Z30 RAW, Esc, retained selection and image click exit.'
 foreach($style in '向左推移','向右擦除'){
    Invoke-Control '幻灯片'
    Invoke-Control $style
    Invoke-Control '缩短 · 3 秒'
    Invoke-Control '循环幻灯片播放'
    Invoke-Control '开始幻灯片'
    Assert-Slide '第 1 / 2 张 · a.jpg'
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $split=$false
    while($clock.Elapsed.TotalSeconds -lt 5){
        $left,$right=Get-SlideColor -Sides
        if($style -eq '向左推移'){$split=$left.B -gt 200 -and $right.R -gt 200}
        else{$split=$left.R -gt 200 -and $right.B -gt 200}
        if($split){break}
        Start-Sleep -Milliseconds 25
    }
    if(!$split){throw "Missing $style split $left vs $right"}
    Start-Sleep -Milliseconds 680
    if((Get-SlideColor).R -lt 200){throw 'Automatic second frame missing'}
    while($clock.Elapsed.TotalSeconds -lt 8 -and (Get-SlideColor).B -lt 230){Start-Sleep -Milliseconds 100}
    if((Get-SlideColor).B -lt 230){throw 'Did not loop back to first frame'}
    [SlideTest]::Key($proc.MainWindowHandle,27,1)
    Assert-Slide '幻灯片'
    Write-Result "PASS $style at opposite sides $left vs $right, second frame red and automatic loop to blue"
 }
 Invoke-Control '照片 a.jpg'
 Invoke-Control '两张图像'
 Invoke-Control '100% 原尺寸'
 Assert-Slide '*a.jpg*已就绪 100% 400×240*'
 Assert-Slide '*b.NEF*已就绪 100% 5568×3712*'
 Invoke-Control '幻灯片'
 Invoke-Control '当前筛选（3 张）'
 Invoke-Control '直接切换'
 Invoke-Control '开始幻灯片'
 Assert-Slide '第 1 / 3 张 · a.jpg'
 Invoke-Control '暂停幻灯片'
 Invoke-Control '上一张幻灯片'
 Assert-Slide '第 3 / 3 张 · c.jpg'
 Invoke-Control '退出全屏 Esc'
 Assert-Slide '*a.jpg*已就绪 100% 400×240*'
 Assert-Slide '*b.NEF*已就绪 100% 5568×3712*'
 Write-Result 'PASS retained both original comparison panes and native zoom after viewing c.jpg.'
 foreach($photo in $photos){if((Get-FileHash -LiteralPath $photo.Path).Hash -ne $photo.Hash){throw 'Photo modified'}}
 Write-Result 'PASS source hashes unchanged.'
}finally{Close-Trial;Write-Host "Evidence: $run"}
