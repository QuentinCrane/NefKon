[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath, [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-interactions'))
$ErrorActionPreference='Stop'
if(-not ('NefKonTestMouse' -as [type])){
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class NefKonTestMouse {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L,T,R,B; }
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h,out Rect r);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint msg,IntPtr wp,IntPtr lp);
  public static void Move(IntPtr h,double x,double y) {
    Rect r; if(!GetClientRect(h,out r))throw new Exception("No test window");
    int px=(int)((r.R-1)*x), py=(int)((r.B-1)*y);
    if(!PostMessage(h,0x0200,IntPtr.Zero,(IntPtr)((py<<16)|(px&0xffff))))throw new Exception("No test input");
  }
}
"@
}
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$photos=New-Item -ItemType Directory -Path (Join-Path $run 'photos')
$src=Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF'
$raw=Join-Path $photos 'DSC_4301.NEF'
Copy-Item -LiteralPath $src -Destination $raw
$hash=(Get-FileHash $src).Hash
$log=Join-Path $run 'results.txt'
function Bounds($n) { (Find-Control $n).Current.BoundingRectangle }
function Change-Thumb($label) {
    Invoke-Control '显示(V)'; Invoke-Control '缩略图尺寸*'; Invoke-Control $label
    if(Find-Control '胶片显示窗格*'){Invoke-Control '显示(V)'}
}
function Trial { $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru; Wait-ForControl '照片画布*' }
try {
    Trial
    $fit=(Find-Control '缩放倍率 *').Current.Name
    Wait-ForControl '照片画布*'; Invoke-Control '照片画布*'
    Wait-ForControl '缩放倍率 100%'
    Invoke-Control '放大'
    Wait-ForControl '缩放倍率 125%'
    Wait-ForControl '照片画布*'; Invoke-Control '照片画布*'
    Wait-ForControl $fit
    Write-Result "PASS image-surface invocation: $fit -> 100% -> 125% -> $fit."
    # The photograph histogram is a viewer overlay, not the independently expandable right palette.
    $right=(Find-Control '*  直方图').Current.Name
    Invoke-Control '直方图'; Wait-ForControl '图上直方图'
    $area=(Bounds '照片画布*'); $overlay=Bounds '图上直方图'
    if($overlay.Left -lt $area.Left -or $overlay.Left -lt ($area.Left+$area.Width/2) -or $overlay.Top -gt ($area.Top+$area.Height/2)){throw "Histogram not at viewer upper right: $area / $overlay"}
    if((Find-Control '*  直方图').Current.Name -ne $right){throw 'Bottom tool altered side palette'}
    Invoke-Control '直方图'
    if(Find-Control '图上直方图'){throw 'Overlay did not turn off'}
    Write-Result "PASS viewer histogram appeared at ($($overlay.Left),$($overlay.Top)); right palette unchanged."
    $height=(Bounds '导入').Height
    Invoke-Control '窗口(W)'; Invoke-Control '自定义工具栏*'; Invoke-Control '仅图标'
    if(Find-Control '工具栏显示'){Invoke-Control '窗口(W)'}
    $compact=(Bounds '导入').Height
    if($height-$compact -lt 10){throw "Expected compact toolbar: $height -> $compact"}
    $before=(Bounds '缩略图网格').Top
    Invoke-Control '收起工具栏'
    Wait-ForControl '展开工具栏'
    if(Find-Control '导入'){throw 'Toolbar did not hide'}
    $hidden=(Bounds '缩略图网格').Top
    if($hidden -ge $before){throw "Space not reclaimed: $before -> $hidden"}
    Close-Trial; Trial; Wait-ForControl '展开工具栏'
    Invoke-Control '展开工具栏'; Wait-ForControl '导入'
    if([Math]::Abs((Bounds '导入').Height-$compact) -gt 1){throw 'Icons-only choice lost on restart'}
    Write-Result "PASS toolbar heights $height / $compact px; collapsed reclaimed $($before-$hidden) px; both restored across restart."
    Change-Thumb '小'; $smallFilm=(Bounds '照片 DSC_4301.NEF').Width
    Change-Thumb '大'; $largeFilm=(Bounds '照片 DSC_4301.NEF').Width
    if($largeFilm -le $smallFilm+10){throw "Filmstrip did not enlarge: $smallFilm -> $largeFilm"}
    Invoke-Control '缩略图网格'
    Change-Thumb '小'; $smallGrid=(Bounds '照片 DSC_4301.NEF').Width
    Change-Thumb '大'; $largeGrid=(Bounds '照片 DSC_4301.NEF').Width
    if($largeGrid -le $smallGrid+10){throw "Grid did not enlarge: $smallGrid -> $largeGrid"}
    Write-Result "PASS filmstrip width $smallFilm -> $largeFilm; grid width $smallGrid -> $largeGrid physical pixels."
    Invoke-Control '图像查看器'
    Invoke-Control '全屏'; Wait-ForControl '退出全屏 Esc'
    Start-Sleep -Milliseconds 2300
    [NefKonTestMouse]::Move($proc.MainWindowHandle,0.5,0.5); Start-Sleep -Milliseconds 500
    if((Find-Control '退出全屏 Esc') -or (Find-Control '焦点显示')){throw 'Fullscreen chrome still visible in center'}
    [NefKonTestMouse]::Move($proc.MainWindowHandle,0.5,0.999); Wait-ForControl '焦点显示'
    if(Find-Control '退出全屏 Esc'){throw 'Moving to bottom revealed wrong toolbar'}
    [NefKonTestMouse]::Move($proc.MainWindowHandle,0.5,0.001); Wait-ForControl '退出全屏 Esc'
    Invoke-Control '退出全屏 Esc'; Wait-ForControl '缩略图网格'
    Write-Result 'PASS fullscreen center hides both bars; moving inside bottom/top window edge reveals the appropriate toolbar without moving desktop pointer.'
    Close-Trial
    if((Get-FileHash $raw).Hash -ne $hash -or (Get-FileHash $src).Hash -ne $hash -or (Test-Path (Join-Path $photos 'NefKon Edits'))){throw 'Viewing touched source or created an edit record'}
    Write-Result 'PASS original and copy unchanged; no review/edit record created.'
    Trial; Wait-ForControl 'RAW 显影*'
    if(!(Find-Control 'EV 增加')) { Invoke-Control '高级设定' }
    Wait-ForControl 'EV 增加'; Invoke-Control 'EV 增加'; Wait-ForControl 'RAW 显影*+0.01 EV*'
    Invoke-Control 'EV 减少'; Wait-ForControl 'RAW 显影*+0.00 EV*'
    $previous=-1
    foreach($item in '合并 RAW + JPEG','将连拍序列显示为一张*','焦点显示','参考网格','拍摄信息','直方图','逆时针旋转 90°','顺时针旋转 90°'){
        $left=(Bounds $item).Left
        if($left -le $previous){throw "Bottom toolbar out of order at $item ($left <= $previous)"}
        $previous=$left
    }
    if((Find-Control '将连拍序列显示为一张*').Current.IsEnabled){throw 'Unimplemented sequence grouping must not be selectable'}
    Invoke-Control '顺时针旋转 90°'
    $rec=Join-Path $photos 'NefKon Edits/DSC_4301.NEF.toml'
    $limit=(Get-Date).AddSeconds(12)
    while((Get-Date) -lt $limit -and !(Select-String -LiteralPath $rec -Pattern '^turns = 1$' -Quiet -EA SilentlyContinue)){Start-Sleep -Milliseconds 300}
    if(!(Select-String -LiteralPath $rec -Pattern '^turns = 1$' -Quiet)){throw 'Right rotation was not saved'}
    Invoke-Control '逆时针旋转 90°'
    $limit=(Get-Date).AddSeconds(12)
    while((Get-Date) -lt $limit -and !(Select-String -LiteralPath $rec -Pattern '^turns = 0$' -Quiet -EA SilentlyContinue)){Start-Sleep -Milliseconds 300}
    if(!(Select-String -LiteralPath $rec -Pattern '^turns = 0$' -Quiet)){throw 'Left rotation did not restore orientation'}
    Write-Result 'PASS all eight bottom controls ordered; sequence disabled; rotate-right and rotate-left changed only the isolated edit recipe.'
    Close-Trial
    if((Get-FileHash $src).Hash -ne $hash -or (Get-FileHash $raw).Hash -ne $hash){throw 'Exposure test modified RAW'}
    Write-Result 'PASS reference adjustment panel buttons +0.01 EV and back to 0.00 EV on a disposable recipe, RAW untouched.'

} catch { if($proc -and !$proc.HasExited){ Get-Controls | ForEach-Object {$_.Current.Name} | Select-String '缩放倍率|显示工具栏|自定义|工具栏|缩略图|胶片|窗口|图标' | Select-Object -First 35 | Write-Host }; throw } finally { Close-Trial; Write-Host "Evidence: $run" }
