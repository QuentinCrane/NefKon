#Requires -Version 7.2
[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\target\release\nefkon.exe'),[switch]$CheckDialog)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Drawing
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-print-'+[guid]::NewGuid().ToString('N')))
$log=Join-Path $run 'results.txt'
$settings=Join-Path $run 'settings'
$src=New-Item -ItemType Directory -Path (Join-Path $run '图库')
$photos=@('DSC_4301.NEF','DSC_4305.JPG','DSC_4345.NEF')
foreach($name in $photos){Copy-Item -LiteralPath (Join-Path $PSScriptRoot "..\samples\$name") -Destination (Join-Path $src $name)}
$raw=Join-Path $src $photos[0]
$hashes=Get-ChildItem $src -File|Get-FileHash
if(!('PrintProof' -as [type])){
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class PrintProof{
 [StructLayout(LayoutKind.Sequential)] public struct Rect {public int L,T,R,B;}
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out Rect r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
}
"@
}
function Save-Proof($File){
 $h=$proc.MainWindowHandle
 $r=New-Object PrintProof+Rect
 if(![PrintProof]::GetWindowRect($h,[ref]$r)){throw 'Missing trial window'}
 $bmp=[Drawing.Bitmap]::new(($r.R-$r.L),($r.B-$r.T))
 try{
    $g=[Drawing.Graphics]::FromImage($bmp)
    try{
        $dc=$g.GetHdc()
        try{if(![PrintProof]::PrintWindow($h,$dc,2)){throw 'Cannot read trial window'}}finally{$g.ReleaseHdc($dc)}
    }finally{$g.Dispose()}
    $bmp.Save((Join-Path $run $File),[Drawing.Imaging.ImageFormat]::Png)
 }finally{$bmp.Dispose()}
}
function Start-PrintTrial{
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 $deadline=(Get-Date).AddSeconds(40)
 while(!$proc.HasExited -and !$proc.MainWindowTitle -and (Get-Date) -lt $deadline){Start-Sleep -Milliseconds 250;$proc.Refresh()}
 Wait-ForControl 'RAW 显影*'
}
function Set-Field($label,$value){
 $box=Find-Control $label
 if(!$box){throw "Missing $label"}
 $box.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($value)
 Start-Sleep -Milliseconds 240
}
function Stop-PrintDialog{
 # Cancel only in the common dialog belonging to our isolated NefKon test process.
 $root=[Windows.Automation.AutomationElement]::RootElement
 $filter=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ProcessIdProperty,[int]$proc.Id)
 $until=(Get-Date).AddSeconds(50)
 $cancelId=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::AutomationIdProperty,'2')
 while((Get-Date) -lt $until){
  try{
   foreach($win in $root.FindAll([Windows.Automation.TreeScope]::Children,$filter)){
    if($win.Current.ClassName -ne '#32770' -or $win.Current.Name -notmatch '打印|Print'){continue}
    foreach($button in $win.FindAll([Windows.Automation.TreeScope]::Descendants,$cancelId)){
     if($button.Current.ControlType -ne [Windows.Automation.ControlType]::Button -or $button.Current.Name -notmatch '取消|Cancel' -or !$button.Current.IsEnabled){continue}
     $action=$null
     if(!$button.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$action)){continue}
     $action.Invoke()
     return
    }
   }
  }catch [Windows.Automation.ElementNotAvailableException]{}
  Start-Sleep -Milliseconds 250
 }
 throw 'Could not locate system cancel button'
}
try{
 Start-PrintTrial
 Invoke-Control '打印'
 Invoke-Control '当前筛选的全部照片'
 Invoke-Control '2 张'
 Invoke-Control '150 dpi'
 Invoke-Control '打印照片信息'
 foreach($label in '文件名','拍摄日期','拍摄时间','相机及镜头','快门、光圈、ISO 和焦距'){Invoke-Control $label}
 Set-Field '打印图像注释' '江畔观察 · 内部选片'
 Invoke-Control '页眉和页脚'
 Set-Field '打印页眉' '冬日水鸟  /  选片样张'
 Set-Field '打印页脚' 'NefKon    摄影记录'
 Invoke-Control '打印页码'
 Invoke-Control '包含总页数'
 Invoke-Control '保存打印设置'
 Wait-ForControl '已保存排版和文字*'
 Wait-ForControl '页面预览已就绪'
 Save-Proof 'info.png'
 Invoke-Control '下一页预览'
 Wait-ForControl '3 张照片 · 第 2 / 2 页'
 Wait-ForControl '页面预览已就绪'
 $pdf=Join-Path $run '信息打印.pdf'
 Set-Field '打印 PDF 目标' $pdf
 Invoke-Control '输出打印 PDF'
 Wait-ForControl '打印 PDF 完成：2 页*'
 $old=(Get-FileHash -LiteralPath $pdf).Hash
 Write-Result 'PASS two-page A4 information PDF with header, footer, comment, capture metadata, page numbers and last partial page.'
 Close-Trial
 Start-PrintTrial
 Invoke-Control '编辑(E)'
 Invoke-Control '全选 Ctrl+A'
 Invoke-Control '打印'
 Invoke-Control '打印多选照片'
 Wait-ForControl '3 张照片 · 第 1 / 2 页'
 Invoke-Control '页眉和页脚'
 $header=(Find-Control '打印页眉').GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).Current.Value
 if($header -ne '冬日水鸟  /  选片样张'){throw "Unexpected header: $header"}
 Invoke-Control '页面布局'
 Invoke-Control '横向'
 Invoke-Control 'A5'
 Invoke-Control '快速打印 RAW（使用内嵌预览）'
 Invoke-Control '居中裁切以填满照片区域'
 Invoke-Control '深色背景'
 Invoke-Control '列和行'
 # A5 landscape cannot fit four rows with every caption enabled. This must not print a clipped layout.
 Wait-ForControl '照片或文字空间不足*'
 if((Find-Control '输出打印 PDF').Current.IsEnabled){throw 'Invalid grid allowed output'}
 Invoke-Control '预设'
 Invoke-Control '4 张'
 Wait-ForControl '3 张照片 · 第 1 / 1 页'
 # A narrow caption may be ellipsized; both statuses require a successfully rendered proof.
 $deadline=(Get-Date).AddSeconds(40); while(!(Find-Control "页面预览已就绪") -and !(Find-Control "本页有 * 行文字已省略部分内容")){if((Get-Date) -gt $deadline){throw "Contact sheet did not render"};Start-Sleep -Milliseconds 250}
 Save-Proof 'index.png'
 $index=Join-Path $run '目录打印.pdf'
 Set-Field '打印 PDF 目标' $index
 Invoke-Control '输出打印 PDF'
 Wait-ForControl '打印 PDF 完成：1 页*'
 Write-Result 'PASS restored settings, selected photos, A5 landscape contact sheet, quick RAW, crop, dark background.'
 Invoke-Control '打印'
 Set-Field '打印 PDF 目标' $pdf
 Invoke-Control '输出打印 PDF'
 Wait-ForControl '输出 PDF 失败：PDF 已存在*'
 if((Get-FileHash -LiteralPath $pdf).Hash -ne $old){throw 'First PDF changed'}
 if($CheckDialog){
    Invoke-Control '打印'
    Invoke-Control '系统打印…'
    Stop-PrintDialog
    Wait-ForControl '已取消系统打印'
    Write-Result 'PASS system dialog cancellation. Did not submit any print job.'
 }
 foreach($file in $hashes){if((Get-FileHash -LiteralPath $file.Path).Hash -ne $file.Hash){throw 'Original changed'}}
 Write-Result 'PASS duplicate refused, original hashes preserved.'
}catch{
 $failure=$_
 Write-Warning ("Print regression: "+$failure.Exception.Message)
 throw
}finally{
 Write-Host "Evidence: $run"
 if($failure){try{Close-Trial}catch{Write-Warning $_.Exception.Message}}else{Close-Trial}
}
