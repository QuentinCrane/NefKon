[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-multi-monitor'),[string]$RestoreFrom='')
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public class SatelliteTest {
 delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb,IntPtr l);
 [DllImport("user32.dll")] static extern int GetWindowText(IntPtr h,StringBuilder b,int len);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr h,uint flags);
 [StructLayout(LayoutKind.Sequential)] public struct Rect{public int L,T,R,B;}
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)] struct Mon{public int size;public Rect monitor,work;public uint flags;[MarshalAs(UnmanagedType.ByValTStr,SizeConst=32)]public string device;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern bool GetMonitorInfo(IntPtr h,ref Mon m);
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Rect r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint msg,IntPtr wp,IntPtr lp);
 public static string Dump(int pid){
  var result=new StringBuilder();EnumWindows(delegate(IntPtr h,IntPtr l){uint p;GetWindowThreadProcessId(h,out p);if(p==pid){var b=new StringBuilder(256);GetWindowText(h,b,b.Capacity);result.AppendLine(h.ToString()+" "+b.ToString());}return true;},IntPtr.Zero);return result.ToString();
 }
 public static IntPtr Find(int pid,string title){
  IntPtr found=IntPtr.Zero; EnumWindows(delegate(IntPtr h,IntPtr l){
   uint p;GetWindowThreadProcessId(h,out p);
   if(p==pid){var b=new StringBuilder(256);GetWindowText(h,b,b.Capacity);if(b.ToString()==title){found=h;return false;}}
   return true;
  },IntPtr.Zero);return found;
 }
 public static string Monitor(IntPtr h){Mon m=new Mon();m.size=Marshal.SizeOf(typeof(Mon));if(!GetMonitorInfo(MonitorFromWindow(h,2),ref m))throw new Exception("Monitor");return m.device;}
 public static Rect Bounds(IntPtr h){Rect r;if(!GetWindowRect(h,out r))throw new Exception("RECT");return r;}
}
"@
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$photos=New-Item -ItemType Directory -Path (Join-Path $run 'photos')
$settings=Join-Path $run 'settings';$log=Join-Path $run 'results.txt'
$names=@('DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF');$hash=@{}
foreach($n in $names){$src=Join-Path $PSScriptRoot ('..\samples\'+$n);$hash[$n]=(Get-FileHash $src).Hash;Copy-Item $src $photos}
$raw=Join-Path $photos $names[0]
$rootTitle='NefKon   /   影像工作区';$adjust='NefKon · 独立调整 / 信息';$browser='NefKon · 独立浏览器 / 胶片';$compare='NefKon · 第二张照片'
function Window($title){[SatelliteTest]::Find($proc.Id,$title)}
function WaitWin($title){$deadline=(Get-Date).AddSeconds(30);while((Get-Date)-lt$deadline){if($proc.HasExited){throw "App exited $($proc.ExitCode) while waiting $title"};$h=Window $title;if($h -ne [IntPtr]::Zero){return $h};Start-Sleep -Milliseconds 150};throw "No native window: $title. Windows: $([SatelliteTest]::Dump($proc.Id))"}
function Use($title){$script:handle=WaitWin $title}
function Get-Controls {
 $a=[Windows.Automation.AutomationElement]::FromHandle($script:handle)
 $a.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
}
function RootMenu($label){Use $rootTitle;Invoke-Control '窗口(W)';Invoke-Control '多显示器工作区*';Invoke-Control $label}
function StartRun([switch]$RestoreLaunch) {$env:RUST_BACKTRACE='1';$launchFlag=if($RestoreLaunch){'--restore-multi-layout '}else{''};$script:proc=Start-Process -FilePath $exe -RedirectStandardError (Join-Path $run ('stderr-'+[guid]::NewGuid().ToString('N')+'.txt')) -ArgumentList ($launchFlag+'--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru;Use $rootTitle;Wait-ForControl 'RAW 显影*'}
function CloseRun {
 if($proc.HasExited){return}
 $h=Window $rootTitle
 if($h -ne [IntPtr]::Zero){[void][SatelliteTest]::PostMessage($h,0x10,[IntPtr]::Zero,[IntPtr]::Zero)}
 if(!$proc.WaitForExit(12000)){Write-Warning "Isolated test process did not close; terminating only test PID $($proc.Id)";Stop-Process -Id $proc.Id}
}
function OnMonitor($title,$role,$number,$expected){
 Use $rootTitle;Invoke-Control '窗口(W)';Invoke-Control '多显示器工作区*';Invoke-Control '分配窗口到显示器*';Invoke-Control "$role*";Invoke-Control "显示器 $number *"
 $deadline=(Get-Date).AddSeconds(10);$h=Window $title
 while((Get-Date)-lt$deadline){if([SatelliteTest]::Monitor($h) -eq $expected){return};Start-Sleep -Milliseconds 200}
 throw "$title not on $expected (current $([SatelliteTest]::Monitor($h)))"
}
function Capture($title,$i){
 $h=Window $title;$r=[SatelliteTest]::Bounds($h)
 $w=$r.R-$r.L;$height=$r.B-$r.T
 $bmp=[Drawing.Bitmap]::new($w,$height)
 try{$g=[Drawing.Graphics]::FromImage($bmp);try{$dc=$g.GetHdc();try{$ok=[SatelliteTest]::PrintWindow($h,$dc,2)}finally{$g.ReleaseHdc($dc)}}finally{$g.Dispose()}
 if($ok){$bmp.Save((Join-Path $run ("native-$i.png")),[Drawing.Imaging.ImageFormat]::Png);Write-Host "Captured actual window $title"}else{Write-Warning "PrintWindow unavailable for $title"}
 }finally{$bmp.Dispose()}
}
try{
 if($RestoreFrom){
  New-Item -ItemType Directory $settings | Out-Null;Copy-Item -LiteralPath $RestoreFrom -Destination (Join-Path $settings 'preferences.toml')
  StartRun -RestoreLaunch;Start-Sleep -Milliseconds 800
  Use $rootTitle;Get-Controls|ForEach-Object {$_.Current.Name}|Select-String '恢复|多屏|布局|读取失败|设置'|Write-Host
  $aw=WaitWin $adjust;$bw=WaitWin $browser;$cw=WaitWin $compare
  Write-Result "PASS restore native windows $aw $bw $cw"
  RootMenu '全部收回主窗口';CloseRun;return
 }
 StartRun
 $root=Window $rootTitle
 RootMenu '分离调整 / 信息';$aw=WaitWin $adjust;Start-Sleep -Milliseconds 700;Capture $adjust 0
 RootMenu '分离浏览器 / 胶片';$bw=WaitWin $browser;Start-Sleep -Milliseconds 700;Capture $browser 1
 $screens=@([Windows.Forms.Screen]::AllScreens | Sort-Object {$_.WorkingArea.X},{$_.WorkingArea.Y})
 if($screens.Count -ge 2){
  OnMonitor $adjust '调整 / 信息' 1 $screens[0].DeviceName
  OnMonitor $browser '浏览器 / 胶片' $screens.Count $screens[-1].DeviceName
  Write-Result "PASS tool window on $($screens[0].DeviceName), browser on $($screens[-1].DeviceName); $($screens.Count) enumerated monitors."
 }
 RootMenu '分离双屏第二张照片';$cw=WaitWin $compare;Start-Sleep -Milliseconds 1400;Capture $compare 2
 Use $rootTitle;Wait-ForControl '1*DSC_4301.NEF*已就绪*'
 if(Find-Control '2*DSC_4333.NEF*已就绪*'){throw 'Second pane still occupies first window'}
 if(@($root,$aw,$bw,$cw|Select-Object -Unique).Count -ne 4){throw 'Expected distinct native top-level windows'}
 Invoke-Control '100% 原尺寸';Wait-ForControl '1*DSC_4301.NEF*已就绪 100%*'
 Start-Sleep -Milliseconds 1200;Capture $compare 'linked-100';RootMenu '双屏联动缩放与平移';Use $rootTitle; if(Find-Control '分配窗口到显示器*'){Invoke-Control '窗口(W)'};RootMenu '第二张照片适窗';Use $rootTitle;Wait-ForControl '1*DSC_4301.NEF*已就绪 100%*';Start-Sleep -Milliseconds 900;Capture $compare 'independent-fit'
 Write-Result 'PASS distinct native HWNDs, standalone primary compare pane, linked native zoom and independent-fit operation.'
 if($screens.Count -ge 2){OnMonitor $compare '双屏第二张照片' $screens.Count $screens[-1].DeviceName}
 RootMenu '记住当前多屏布局'
 RootMenu '全部收回主窗口';Start-Sleep -Milliseconds 800
 foreach($n in $adjust,$browser,$compare){if((Window $n) -ne [IntPtr]::Zero){throw "$n not closed"}}
 Wait-ForControl '2*DSC_4333.NEF*已就绪*'
 CloseRun
 StartRun;Use $rootTitle;Invoke-Control '窗口(W)';Invoke-Control '恢复已保存多屏布局';$aw=WaitWin $adjust;$bw=WaitWin $browser;$cw=WaitWin $compare
 Start-Sleep -Milliseconds 1400
 if($screens.Count -ge 2){
  if([SatelliteTest]::Monitor($aw) -ne $screens[0].DeviceName -or [SatelliteTest]::Monitor($bw) -ne $screens[-1].DeviceName){throw 'Restored window monitor differs'}
 }
 [void][SatelliteTest]::PostMessage($aw,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
 Start-Sleep -Milliseconds 600
 if((Window $adjust) -ne [IntPtr]::Zero){throw 'Inspector did not re-dock'}
 Use $rootTitle;Wait-ForControl '调整'
 RootMenu '全部收回主窗口';CloseRun
 foreach($n in $names){
  if((Get-FileHash (Join-Path $photos $n)).Hash -ne $hash[$n] -or (Get-FileHash (Join-Path $PSScriptRoot ('..\samples\'+$n))).Hash -ne $hash[$n]){throw "RAW changed $n"}
 }
 Write-Result 'PASS saved native placement and explicit restore, close/re-dock, hashes unchanged.'
}catch{Write-Host "Own windows: $([SatelliteTest]::Dump($proc.Id))";if(Test-Path (Join-Path $run "panic.txt")){Get-Content (Join-Path $run "panic.txt")|Write-Host};throw}finally{if($proc -and !$proc.HasExited){CloseRun};Write-Host "Evidence: $run"}
