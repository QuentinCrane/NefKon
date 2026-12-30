#Requires -Version 7.2
[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),[switch]$OnlyControls)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
if(-not ('NefKonZoomTest' -as [type])){Add-Type @"
using System;using System.Runtime.InteropServices;
public class NefKonZoomTest {
 [StructLayout(LayoutKind.Sequential)] struct Point {public int X,Y;}
 [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr h,ref Point p);
 [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
 static IntPtr Pack(int x,int y){return (IntPtr)((y<<16)|(x&65535));}
 static void Send(IntPtr h,uint msg,int w,int x,int y){if(!PostMessage(h,msg,(IntPtr)w,Pack(x,y)))throw new Exception("unable to post test input");}
 public static void Move(IntPtr h,int x,int y,bool held=false){Point p=new Point{X=x,Y=y};ScreenToClient(h,ref p);Send(h,0x200,held?1:0,p.X,p.Y);}
 public static void Button(IntPtr h,int x,int y,bool down){Point p=new Point{X=x,Y=y};ScreenToClient(h,ref p);Send(h,down?0x201u:0x202u,down?1:0,p.X,p.Y);}
 public static void Wheel(IntPtr h,int x,int y,int delta){Send(h,0x20a,delta<<16,x,y);}
}
"@}
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-ux-'+[guid]::NewGuid().ToString('N')))
$settings="$run\settings";$log="$run\results.txt";$trace="$run\viewer.csv"
$src=(Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..\target\Adobe-Reference\inputs\DKAMERA_Z30_ISO6400.NEF')).Path
$raw=Join-Path $run 'verification.NEF';Copy-Item -LiteralPath $src -Destination $raw
$hash=(Get-FileHash -LiteralPath $raw).Hash
$oldTrace=$env:NEFKON_VIEWER_TRACE;$env:NEFKON_VIEWER_TRACE=$trace
function Records {if(Test-Path $trace){@(Get-Content $trace|ConvertFrom-Csv -Header event,sw,sh,vw,vh,cx,cy,ix,iy,vx,vy,ppp,ax,ay,avx,avy)}else{@()}}
function Wait-Event($kind,$after){$deadline=(Get-Date).AddSeconds(25);do{$recs=@(Records);$match=@($recs|Select-Object -Skip $after|Where event -eq $kind);if($match){return $match[-1]};Start-Sleep -Milliseconds 150}while((Get-Date) -lt $deadline);throw "Canvas event not observed: $kind"}
function CheckAnchor($row){$dx=[math]::Abs(([double]$row.ix+[double]$row.ax*[double]$row.sw)-([double]$row.vx+[double]$row.avx*[double]$row.vw));$dy=[math]::Abs(([double]$row.iy+[double]$row.ay*[double]$row.sh)-([double]$row.vy+[double]$row.avy*[double]$row.vh));if($dx -gt 1.5 -or $dy -gt 1.5){throw "anchor error: $dx,$dy"};Write-Result ("PASS anchor error {0:F3}, {1:F3} logical points" -f $dx,$dy)}
try {
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl '照片画布*';Wait-ForControl 'RAW 显影*';$h=[NefKonTrialWindow]::Find($proc);if($h -eq 0){throw 'test window not found'}
 if(!$OnlyControls){
 $rect=(Find-Control '照片画布*').Current.BoundingRectangle;$x=[int]($rect.Left+$rect.Width*.43);$y=[int]($rect.Top+$rect.Height*.53)
 $before=@(Records).Count;[NefKonZoomTest]::Move($h,$x,$y);Start-Sleep -Milliseconds 150;[NefKonZoomTest]::Button($h,$x,$y,$true);Start-Sleep -Milliseconds 150;[NefKonZoomTest]::Button($h,$x,$y,$false);$click=Wait-Event 'click' $before;CheckAnchor $click
 Wait-ForControl '缩放比例 100%';$before=@(Records).Count;[NefKonZoomTest]::Wheel($h,$x,$y,120);$wheel=Wait-Event 'wheel' $before;CheckAnchor $wheel;if([double]$wheel.sw -le [double]$click.sw){throw 'wheel up did not zoom in'};Write-Result "PASS wheel-up increased width $($click.sw) -> $($wheel.sw)."
 $before=@(Records).Count;[NefKonZoomTest]::Wheel($h,$x,$y,-120);$down=Wait-Event 'wheel' $before;CheckAnchor $down;if([math]::Abs([double]$down.sw-[double]$click.sw) -gt 2){throw 'opposite wheel not reciprocal'}
 $before=@(Records).Count;[NefKonZoomTest]::Move($h,$x,$y);[NefKonZoomTest]::Button($h,$x,$y,$true);Start-Sleep -Milliseconds 150;foreach($v in 20,40,60){[NefKonZoomTest]::Move($h,$x+$v,$y-10,$true);Start-Sleep -Milliseconds 160};[NefKonZoomTest]::Button($h,$x+60,$y-10,$false);$drag=Wait-Event 'drag' $before;Start-Sleep -Milliseconds 300;$drag=@(Records|Where event -eq 'drag')[-1];$dx=([double]$drag.ix-[double]$down.ix)*[double]$drag.ppp;$dy=([double]$drag.iy-[double]$down.iy)*[double]$drag.ppp;if([math]::Abs($dx-60) -gt 3 -or [math]::Abs($dy+10) -gt 3){throw "drag screen displacement mismatch $dx,$dy"};Write-Result "PASS drag requested (60,-10), actual ($dx,$dy) physical pixels."
 # Reset with explicit fit control or image click. A deliberate pause avoids double-click pairing.
 Start-Sleep -Milliseconds 700;$before=@(Records).Count;[NefKonZoomTest]::Move($h,$x,$y);[NefKonZoomTest]::Button($h,$x,$y,$true);Start-Sleep -Milliseconds 100;[NefKonZoomTest]::Button($h,$x,$y,$false);$fit=Wait-Event 'fit' $before;if([math]::Abs([double]$fit.cx-.5) -gt .001 -or [math]::Abs([double]$fit.cy-.5) -gt .001){throw 'fit not centered'};Write-Result 'PASS click returns centered fit.'
 }
 # Integrated native Windows controls; check state rather than changing user's window.
 Invoke-Control '最大化窗口';Start-Sleep -Milliseconds 400;if(![NefKonZoomTest]::IsZoomed($h)){throw 'maximize did not reach native state'};Invoke-Control '还原窗口';Start-Sleep -Milliseconds 400;if([NefKonZoomTest]::IsZoomed($h)){throw 'restore did not reach native state'};Write-Result 'PASS custom caption maximize/restore invoke native Windows state.'
 if((Get-FileHash -LiteralPath $raw).Hash -ne $hash -or (Get-FileHash -LiteralPath $src).Hash -ne $hash){throw 'source changed'};Write-Result 'PASS source RAW and public original unchanged.'
}catch{Write-Result ("FAIL: "+$_);throw}finally{try{Close-Trial}catch{Write-Warning $_;if($script:proc -and !$script:proc.HasExited){Stop-Process -Id $script:proc.Id}};[Environment]::SetEnvironmentVariable('NEFKON_VIEWER_TRACE',$oldTrace,'Process');Write-Host "Evidence: $run"}
