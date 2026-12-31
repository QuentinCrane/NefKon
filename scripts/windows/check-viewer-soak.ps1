#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,
      [Parameter(Mandatory)][string]$WorkRoot,
      [ValidateRange(10,500)][int]$Rounds=100,[switch]$ProbeOnly,[switch]$CollectClientGarbage)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
. (Join-Path $PSScriptRoot 'measure-gpu.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$root=(New-Item -ItemType Directory (Join-Path $WorkRoot ('soak-'+[guid]::NewGuid().ToString('N')))).FullName
$photos=(New-Item -ItemType Directory (Join-Path $root 'photos')).FullName
$settings=Join-Path $root 'settings';$log=Join-Path $root 'results.txt'
$names=@('DSC_4301.NEF','DSC_4345.NEF','DSC_4405.NEF')
$ev=@('+0.00','+0.50','-0.70')
$edits=(New-Item -ItemType Directory (Join-Path $photos 'NefKon Edits')).FullName
$sourceHashes=@{}
for($i=0;$i-lt$names.Count;$i++){
 $n=$names[$i];$src=(Resolve-Path (Join-Path $PSScriptRoot ('..\..\samples\'+$n))).Path
 Copy-Item -LiteralPath $src -Destination $photos
 $sourceHashes[$n]=(Get-FileHash -LiteralPath $src).Hash
 @('version = 2','[edits]',"ev = $($ev[$i].TrimStart('+'))")|Set-Content -LiteralPath (Join-Path $edits "$n.toml") -Encoding ascii
}
# UIA only: every control is located under this one process.
$trace=Join-Path $root 'preview-trace.tsv';$oldTrace=$env:NEFKON_PREVIEW_TRACE;$env:NEFKON_PREVIEW_TRACE=$trace
$records=[Collections.Generic.List[object]]::new()
$script:proc=$null;$sampler=$null;$trialRoot=$null
$cache=[Windows.Automation.CacheRequest]::new();$cache.Add([Windows.Automation.AutomationElement]::NameProperty)
function Find-Fast($pattern){
 if(!$script:trialRoot){
  $window=[NefKonTrialWindow]::Find($proc)
  if($window-eq[IntPtr]::Zero){return}
  $script:trialRoot=[Windows.Automation.AutomationElement]::FromHandle($window)
 }
 $scope=$cache.Activate()
 try{$elements=$script:trialRoot.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
 finally{$scope.Dispose()}
 if(!$elements.Count){$script:trialRoot=$null;return}
 foreach($el in $elements){if($el.Cached.Name-like$pattern){return $el}}
}
function Wait-Fast($pattern){
 $limit=(Get-Date).AddSeconds(40)
 do{
  if($proc.HasExited){throw "App exited waiting for $pattern"}
  try{if(Find-Fast $pattern){return}}catch{$script:trialRoot=$null}
  Start-Sleep -Milliseconds 25
 }while((Get-Date)-lt$limit)
 throw "Timeout $pattern"
}
function Wait-Accepted($name,$exposure,[int]$previousId){
 $deadline=(Get-Date).AddSeconds(45)
 do{
  if($proc.HasExited){throw 'Application exited'}
  if(Test-Path -LiteralPath $trace){
   foreach($line in (Get-Content -LiteralPath $trace -Tail 30)){
    $fields=$line -split "`t",5
    if($fields.Count-eq5 -and $fields[2]-eq'accept' -and $fields[3]-eq$name -and $fields[4].StartsWith("Ready ev=$exposure ") -and [int]$fields[1]-gt$previousId){return [int]$fields[1]}
   }
  }
  Start-Sleep -Milliseconds 25
 }while((Get-Date)-lt$deadline)
 throw "No new exact accepted preview: $name $exposure after generation $previousId"
}
function Invoke-Fast($name){
 $el=Find-Fast $name
 if(!$el){throw "Missing $name"}
 $pat=$null
 if($el.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$pat)){$pat.Invoke()}
 elseif($el.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pat)){$pat.Select()}
 elseif($el.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$pat)){$pat.Toggle()}
 else{throw "No supported UIA action: $name"}
}
function Sample($index,$kind,$timer){
 $proc.Refresh()
 $records.Add([pscustomobject]@{round=$index;phase=$kind;elapsedMs=[math]::Round($timer.Elapsed.TotalMilliseconds);workingMiB=[math]::Round($proc.WorkingSet64/1MB,2);privateMiB=[math]::Round($proc.PrivateMemorySize64/1MB,2);peakMiB=[math]::Round($proc.PeakWorkingSet64/1MB,2);cpuSeconds=$proc.TotalProcessorTime.TotalSeconds;threads=$proc.Threads.Count})
}
$clock=[Diagnostics.Stopwatch]::StartNew()
try{
 $raw=Join-Path $photos $names[0]
 $proc=Start-Process $exe -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 $sampler=Start-GpuSampler $proc
 Wait-Fast 'RAW 显影*+0.00 EV*'
 $lastId=Wait-Accepted $names[0] $ev[0] 0
 Start-Sleep -Seconds 3
 Sample 0 'ready' $clock
 for($n=1;$n-le$Rounds;$n++){
  $t=[Diagnostics.Stopwatch]::StartNew()
  if($ProbeOnly){
   foreach($unused in 1..3){if(!(Find-Fast 'RAW 显影*+0.00 EV*')){throw 'Missing retained preview during UIA-only query'}}
   if($CollectClientGarbage-and$n%10-eq0){[GC]::Collect();[GC]::WaitForPendingFinalizers();[GC]::Collect()}
   Sample $n 'uia-read-only' $t; if($n%20-eq0){$records|Export-Csv (Join-Path $root 'samples.csv') -Encoding utf8};continue
  }
  # Issue requests without waiting between them. Only the final unique EV
  # can satisfy the frame-ready assertion.
  foreach($j in @((($n+1)%3),(($n+2)%3),($n%3))){
   Invoke-Fast ("照片 "+$names[$j])
  }
  Wait-Fast ("RAW 显影*"+$ev[$n%3]+" EV*")
  $lastId=Wait-Accepted $names[$n%3] $ev[$n%3] $lastId
  if($CollectClientGarbage-and$n%10-eq0){[GC]::Collect();[GC]::WaitForPendingFinalizers();[GC]::Collect()}
  Sample $n 'rapid-final-ready' $t
  if($n%10-eq0){
   $t.Restart();Invoke-Fast '100% 原尺寸';Wait-Fast 'RAW 显影*原尺寸纹理*'
   $lastId=Wait-Accepted $names[$n%3] $ev[$n%3] $lastId
   Sample $n 'native-ready' $t
   $t.Restart();Invoke-Fast '适合窗口';$lastId=Wait-Accepted $names[$n%3] $ev[$n%3] $lastId
   Sample $n 'fit-recovery' $t
  }
  if($n%20-eq0){$records|Export-Csv (Join-Path $root 'samples.csv') -Encoding utf8}
 }
 # After the sequence has settled, use per-engine formatted counter deltas, not
 # raw cumulative GPU running time. Engine sums are not whole-device utilization.
 Start-Sleep -Seconds 3
 $clock.Restart();Sample $Rounds 'idle-start' $clock
 $gpuCategory=[Diagnostics.PerformanceCounterCategory]::new('GPU Engine')
 $gpuCounters=@($gpuCategory.GetInstanceNames()|Where-Object {$_ -like "pid_$($proc.Id)_*"}|ForEach-Object {[Diagnostics.PerformanceCounter]::new('GPU Engine','Utilization Percentage',$_,$true)})
 $gpuIdle=[Collections.Generic.List[object]]::new()
 try{
  foreach($c in $gpuCounters){[void]$c.NextValue()}
  for($k=1;$k-le30;$k++){
   Start-Sleep -Seconds 1
   foreach($c in $gpuCounters){
    try{$v=$c.NextValue();$gpuIdle.Add([pscustomobject]@{second=$k;engine=$c.InstanceName;percent=$v})}catch{}
   }
  }
 }finally{foreach($c in $gpuCounters){$c.Dispose()}}
 $gpuIdle|Export-Csv (Join-Path $root 'gpu-idle.csv') -Encoding utf8
 Sample $Rounds 'idle-after-soak' $clock
 $records|Export-Csv (Join-Path $root 'samples.csv') -Encoding utf8
 foreach($name in $names){
  if((Get-FileHash -LiteralPath (Join-Path $photos $name)).Hash-ne$sourceHashes[$name]){throw "Isolated original changed: $name"}
 }
 if($ProbeOnly){Write-Result "PASS $($Rounds*3) read-only UIA tree queries without switch, original SHA unchanged."}
 else{Write-Result "PASS $Rounds rounds, $($Rounds*3) rapid selections, $([int]($Rounds/10)) native-size transitions, 30-second post-soak idle, original SHA unchanged."}
}finally{
 try{Close-Trial}finally{
  if($sampler){
   $peak=Complete-GpuSampler $sampler (Join-Path $root 'gpu.csv')
   Write-Result ("GPU peak dedicated={0} MiB shared={1} MiB simultaneous={2} MiB samples={3}" -f $peak.dedicatedMiB,$peak.sharedMiB,$peak.simultaneousMiB,$peak.samples)
  }
  if($null-eq$oldTrace){Remove-Item Env:NEFKON_PREVIEW_TRACE -ErrorAction SilentlyContinue}else{$env:NEFKON_PREVIEW_TRACE=$oldTrace}
  Write-Host "Evidence: $root"
 }
}
