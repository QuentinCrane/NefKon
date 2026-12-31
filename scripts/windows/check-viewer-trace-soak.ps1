#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$WorkRoot,[ValidateRange(10,1000)][int]$Rounds=100)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'trial-window.ps1')
# Do not create a UI Automation client: the purpose is to isolate its overhead.
# Messages are addressed exclusively to the test process's own workspace window.
if(!('NefKonSoakKeys' -as [type])){Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class NefKonSoakKeys {
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] static extern uint MapVirtualKey(uint key,uint mode);
 public static void Send(IntPtr h,int pid,uint key){
  uint owner;
  if(h==IntPtr.Zero || GetWindowThreadProcessId(h,out owner)==0 || owner!=pid)throw new Exception("isolated window ownership changed");
  uint bits=1u|(MapVirtualKey(key,0)<<16)|0x01000000u;
  if(!PostMessage(h,0x100,(IntPtr)key,(IntPtr)bits)||!PostMessage(h,0x101,(IntPtr)key,(IntPtr)(bits|0xC0000000u)))throw new Exception("targeted key message failed");
 }
}
"@}
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$root=(New-Item -ItemType Directory (Join-Path $WorkRoot ('trace-soak-'+[guid]::NewGuid().ToString('N')))).FullName
$photos=(New-Item -ItemType Directory (Join-Path $root 'photos')).FullName
$settings=Join-Path $root 'settings';$trace=Join-Path $root 'preview-trace.tsv';$old=$env:NEFKON_PREVIEW_TRACE;$env:NEFKON_PREVIEW_TRACE=$trace
$names=@('DSC_4301.NEF','DSC_4345.NEF','DSC_4405.NEF');$hashes=@{}
foreach($n in $names){$src=(Resolve-Path (Join-Path $PSScriptRoot ('..\..\samples\'+$n))).Path;Copy-Item -LiteralPath $src -Destination $photos;$hashes[$n]=(Get-FileHash $src).Hash}
$records=[Collections.Generic.List[object]]::new();$proc=$null;$last=0;$clock=[Diagnostics.Stopwatch]::StartNew()
function Wait-Final([string]$name,[int]$after){
 $end=(Get-Date).AddSeconds(15)
 do{
  if($proc.HasExited){throw 'Isolated process exited'}
  if(Test-Path $trace){foreach($line in (Get-Content $trace -Tail 20)){
   $p=$line -split "`t",5
   if($p.Count-eq5-and$p[2]-eq'accept'-and$p[3]-eq$name-and$p[4].StartsWith('Ready ev=+0.00 ')-and[int]$p[1]-gt$after){return [int]$p[1]}
  }}
  Start-Sleep -Milliseconds 25
 }while((Get-Date)-lt$end)
 throw "No fresh target key acceptance for $name after $after"
}
function Record([int]$round){$proc.Refresh();$records.Add([pscustomobject]@{round=$round;elapsedMs=$clock.ElapsedMilliseconds;workingMiB=[math]::Round($proc.WorkingSet64/1MB,2);privateMiB=[math]::Round($proc.PrivateMemorySize64/1MB,2);peakMiB=[math]::Round($proc.PeakWorkingSet64/1MB,2);cpuSeconds=$proc.TotalProcessorTime.TotalSeconds;threads=$proc.Threads.Count})}
try{
 $raw=Join-Path $photos $names[0];$proc=Start-Process $exe -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 $last=Wait-Final $names[0] 0;$window=[NefKonTrialWindow]::Find($proc); if($window-eq[IntPtr]::Zero){throw 'no isolated workspace window'}
 Start-Sleep -Seconds 3;Record 0
 for($i=1;$i-le$Rounds;$i++){
  foreach($step in @(@(0x27,1),@(0x27,2),@(0x25,1),@(0x25,0))){[NefKonSoakKeys]::Send($window,$proc.Id,$step[0]);$last=Wait-Final $names[$step[1]] $last}
  Record $i
  if($i%20-eq0){$records|Export-Csv (Join-Path $root 'samples.csv') -Encoding utf8}
 }
 Start-Sleep -Seconds 15;Record ($Rounds+1)
 foreach($n in $names){if((Get-FileHash (Join-Path $photos $n)).Hash-ne$hashes[$n]){throw 'Isolated original changed'}}
 "PASS $Rounds rounds / $($Rounds*4) accepted keyboard switches with no UIA, original hashes unchanged"|Tee-Object (Join-Path $root 'results.txt')
}finally{
 $records|Export-Csv (Join-Path $root 'samples.csv') -Encoding utf8
 if($proc -and !$proc.HasExited){[void][NefKonTrialWindow]::Close($proc);if(!$proc.WaitForExit(12000)){throw 'Trial did not close'}}
 if($null-eq$old){Remove-Item Env:NEFKON_PREVIEW_TRACE -ErrorAction SilentlyContinue}else{$env:NEFKON_PREVIEW_TRACE=$old}
 "Evidence: $root"
}
