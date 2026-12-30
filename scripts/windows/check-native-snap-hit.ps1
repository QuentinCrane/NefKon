param([Parameter(Mandatory)][string]$Exe,[string]$Repo=(Join-Path $PSScriptRoot '..\..'))
$ErrorActionPreference='Stop'
. "$Repo\scripts\windows\trial-window.ps1"
Add-Type @"
using System;using System.Runtime.InteropServices;
public static class NefKonHitProbe {
 [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr hwnd, uint attribute, out int value, uint cbAttribute);
 public static int CornerPreference(IntPtr hwnd){int value;int hr=DwmGetWindowAttribute(hwnd,33,out value,4);return hr<0?-1:value;}

 [StructLayout(LayoutKind.Sequential)] public struct Rect{public int L,T,R,B;}
 [StructLayout(LayoutKind.Sequential)] struct Point{public int X,Y;}
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h,out Rect r);
 [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h,ref Point p);
 [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr h,uint m,IntPtr w,IntPtr l,uint flags,uint timeout,out IntPtr result);
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
 public static int Hit(IntPtr h,int x,int y){Point p=new Point{X=x,Y=y};if(!ClientToScreen(h,ref p))throw new Exception("client position");IntPtr result;if(SendMessageTimeout(h,0x84,IntPtr.Zero,(IntPtr)((p.Y<<16)|(p.X&65535)),2,1000,out result)==IntPtr.Zero)throw new Exception("hit timeout");return result.ToInt32();}
}
"@
$env:NEFKON_NATIVE_SNAP='1';$temp=New-Item -ItemType Directory (Join-Path $env:TEMP ('NefKon-snaptest-'+[guid]::NewGuid().ToString('N')))
$raw=Join-Path $temp 'verify.NEF';Copy-Item -LiteralPath "$Repo\target\Adobe-Reference\inputs\DKAMERA_Z30_ISO6400.NEF" -Destination $raw
$env:NEFKON_WINDOW_TRACE="$temp\window.txt"
$proc=$null
try{
 $proc=Start-Process -FilePath $Exe -ArgumentList ('--view=single --ui=reference --settings-dir "'+$temp.FullName+'\settings" "'+$raw+'"') -WindowStyle Hidden -PassThru
 $deadline=(Get-Date).AddSeconds(25);$h=[IntPtr]::Zero;do{$h=[NefKonTrialWindow]::Find($proc);if($h-ne0 -and (Test-Path $env:NEFKON_WINDOW_TRACE)){break};Start-Sleep -Milliseconds 200}while((Get-Date)-lt$deadline)
 if($h-eq0){throw 'No window'};Start-Sleep -Milliseconds 250
 $rect=[NefKonHitProbe+Rect]::new();[void][NefKonHitProbe]::GetClientRect($h,[ref]$rect)
 $dpi=[NefKonHitProbe]::GetDpiForWindow($h)
 $width=$rect.R-$rect.L
 # App UI zoom multiplies native DPI. Use the measured rendered titlebar width.
 $geometry=Get-Content $env:NEFKON_WINDOW_TRACE | Where-Object {$_ -match '^bar=\[\[0\.0 0\.0\] - \[(?<width>[0-9.]+) 32\.0\]\]'} | Select-Object -Last 1
 if(!$geometry -or $geometry -notmatch '^bar=\[\[0\.0 0\.0\] - \[(?<width>[0-9.]+) 32\.0\]\]'){throw 'No measured caption width'}
 $scale=$width/[double]::Parse($Matches.width,[Globalization.CultureInfo]::InvariantCulture);$y=[int](16*$scale)
 $hits=@();foreach($offset in 23,69,115,180){$hits+= [NefKonHitProbe]::Hit($h,($width-[int]($offset*$scale)),$y)}
 $hits+= [NefKonHitProbe]::Hit($h,($width-[int](69*$scale)),[int](33*$scale))
 $corner=[NefKonHitProbe]::CornerPreference($h);$result=[ordered]@{pid=$proc.Id;dpi=$dpi;width=$width;close=$hits[0];maximize=$hits[1];minimize=$hits[2];caption=$hits[3];belowCaption=$hits[4];physicalPerPoint=$scale;cornerPreference=$corner};$result|ConvertTo-Json;Get-Content $env:NEFKON_WINDOW_TRACE
 if($hits[1]-ne9 -or $hits[0]-eq9 -or $hits[2]-eq9 -or $hits[3]-eq9 -or $hits[4]-eq9){throw 'native hit target incorrect'}
 if([System.Environment]::OSVersion.Version.Build-ge22000 -and $corner-ne2){throw "DWM ROUND preference not set: $corner"}
 'PASS exact actual HWND HTMAXBUTTON and no false positives outside maximize button; DWM corner preference checked; no mouse moved.'
}finally{if($proc -and !$proc.HasExited){[void][NefKonTrialWindow]::Close($proc);if(!$proc.WaitForExit(12000)){Stop-Process -Id $proc.Id}};Write-Host "Evidence $temp"}