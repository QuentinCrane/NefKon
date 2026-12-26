[CmdletBinding()]
param([string]$Baseline,[ValidateRange(1,500)][int]$Iterations=3,[switch]$FullJpeg,[switch]$GpuMemory,[Parameter(Mandatory)][string]$Candidate,[string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-benchmark'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
if($GpuMemory){
 . (Join-Path $PSScriptRoot 'measure-gpu.ps1')
 $gpuPeaks=New-Object System.Collections.Generic.List[object]
}
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$photos=New-Item -ItemType Directory -Path (Join-Path $run 'photos')
$names=@('DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF')
foreach($n in $names){Copy-Item -LiteralPath (Join-Path $PSScriptRoot ('..\..\samples\'+$n)) -Destination $photos}
$edits=New-Item -ItemType Directory -Path (Join-Path $photos 'NefKon Edits')
# Distinct EV markers prevent a stale frame from satisfying the next wait.
@('version = 2','[edits]','ev = 0.50') | Set-Content -Encoding ascii (Join-Path $edits 'DSC_4333.NEF.toml')
if($FullJpeg){Add-Type -AssemblyName System.Drawing}
$raw=Join-Path $photos $names[0];$log=Join-Path $run 'results.txt'
$records=New-Object System.Collections.Generic.List[object]
# Keep the window for this trial only. Fetch fresh descendant names in one UIA request
# instead of calling back into the viewer for every widget on every polling cycle.
$nameRequest=[Windows.Automation.CacheRequest]::new()
$nameRequest.Add([Windows.Automation.AutomationElement]::NameProperty)
function Find-BenchmarkControl($pattern){
 if(!$script:trialRoot){
  $window=[NefKonTrialWindow]::Find($proc)
  if($window -eq [IntPtr]::Zero){return}
  $script:trialRoot=[Windows.Automation.AutomationElement]::FromHandle($window)
 }
 $scope=$nameRequest.Activate()
 try{
  $elements=$script:trialRoot.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
 }finally{$scope.Dispose()}
 # During startup Windows can initially expose a blank native window before AccessKit.
 if(!$elements.Count){$script:trialRoot=$null;return}
 foreach($el in $elements){
  if($el.Cached.Name -like $pattern){return $el}
 }
}
function WaitVisible($pattern){
 $end=(Get-Date).AddSeconds(60)
 $lastError=''
 while((Get-Date) -lt $end){
  if($proc.HasExited){throw "App exited while waiting for $pattern"}
  try{
   if(Find-BenchmarkControl $pattern){return}
   if(!$firstReady){$script:trialRoot=$null}
  }catch{
   $lastError=$_.Exception.Message
   $script:trialRoot=$null
  }
  Start-Sleep -Milliseconds 25
 }
 throw "Timeout $pattern $lastError"
}
function ClickFast($name){
 $element=Find-BenchmarkControl $name
 if(!$element){throw "Missing $name"}
 $action=$element.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
 $call=[Diagnostics.Stopwatch]::StartNew()
 $action.Invoke()
 $script:invokeMs=$call.Elapsed.TotalMilliseconds
 $script:afterInvoke=[Diagnostics.Stopwatch]::StartNew()
}
function Result($exe,$iteration,$phase,$timer){
 $total=$timer.Elapsed.TotalMilliseconds
 $post=if($phase -ne 'new-process-first-ready'){[math]::Round($script:afterInvoke.Elapsed.TotalMilliseconds,1)}
 $duration=if($phase -ne 'new-process-first-ready'){[math]::Round($script:invokeMs,1)}
 $proc.Refresh()
 $records.Add([pscustomobject]@{
  binary=$exe
  trial=$iteration
  phase=$phase
  ms=[math]::Round($total)
  invokeMs=$duration
  afterInvokeMs=$post
  peakWorkingSetMiB=[math]::Round($proc.PeakWorkingSet64/1MB,1)
 })
}
foreach($iteration in 1..$Iterations){
 foreach($kind in $(if(!$Baseline){'candidate'}elseif($iteration%2 -eq 1){'baseline','candidate'}else{'candidate','baseline'})){
  $path=(Resolve-Path $(if($kind -eq 'baseline'){$Baseline}else{$Candidate})).Path
  $settings=Join-Path $run ("settings-$kind-$iteration")
  $script:trialRoot=$null
  $firstReady=$false
  $sampler=$null
  $script:proc=$null
  try{
   $timer=[Diagnostics.Stopwatch]::StartNew()
   $script:proc=Start-Process -FilePath $path -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
   if($GpuMemory){$sampler=Start-GpuSampler $proc}
   WaitVisible 'RAW 显影*+0.00 EV*';Result $kind $iteration 'new-process-first-ready' $timer
   $firstReady=$true
   foreach($step in @(@('DSC_4333.NEF','first-switch'),@('DSC_4301.NEF','revisit-1'),@('DSC_4333.NEF','revisit-2'),@('DSC_4301.NEF','revisit-3'))){
    Start-Sleep -Milliseconds 200
    $ev=if($step[0] -eq $names[0]){'+0.00'}else{'+0.50'}
    $timer.Restart();ClickFast ('照片 '+$step[0])
    WaitVisible "RAW 显影*$ev EV*";Result $kind $iteration $step[1] $timer
   }
   $timer.Restart();ClickFast '100% 原尺寸';WaitVisible 'RAW 显影*原尺寸纹理*';Result $kind $iteration 'native-100-ready' $timer
   if($FullJpeg){
    ClickFast '文件(F)';WaitVisible '导出…*';ClickFast '导出…*';WaitVisible 'JPEG · 8 位'
    $timer.Restart();ClickFast 'JPEG · 8 位'
    WaitVisible '已导出 *.jpg*';Result $kind $iteration 'full-jpeg' $timer
    $files=@(Get-ChildItem -LiteralPath (Join-Path $photos 'NefKon Exports') -Filter '*.jpg')
    if($files.Count -ne @($records|Where-Object phase -eq 'full-jpeg').Count){throw 'Unexpected export count'}
    $img=[Drawing.Image]::FromFile(($files|Sort-Object LastWriteTimeUtc -Descending)[0].FullName)
    try{if($img.Width -ne 5568 -or $img.Height -ne 3712){throw 'Expected full-size JPEG'}}finally{$img.Dispose()}
   }
  }finally{
   try{Close-Trial}finally{
    if($sampler){
     $peak=Complete-GpuSampler $sampler (Join-Path $run "gpu-$kind-$iteration.csv")
     $gpuPeaks.Add([pscustomobject]@{binary=$kind;trial=$iteration;samples=$peak.samples;dedicatedMiB=$peak.dedicatedMiB;sharedMiB=$peak.sharedMiB;simultaneousMiB=$peak.simultaneousMiB})
     $gpuPeaks|Export-Csv (Join-Path $run 'gpu-peaks.csv') -Encoding utf8
    }
   }
  }
  $records | Export-Csv (Join-Path $run 'timings.csv') -Encoding utf8
 }
}
$records | Group-Object binary,phase | ForEach-Object {
 $m=@($_.Group.ms|Sort-Object)
 if($_.Group[0].phase -ne 'new-process-first-ready'){
  foreach($column in 'invokeMs','afterInvokeMs'){
   $values=@($_.Group.$column|Sort-Object)
   Write-Result ("{0} {1}: p50={2} ms p95={3} ms" -f $_.Name,$column,$values[[math]::Ceiling($values.Count*0.5)-1],$values[[math]::Ceiling($values.Count*0.95)-1])
  }
 }
 Write-Result ("{0}: n={1} p50={2} ms p95={3} ms" -f $_.Name,$m.Count,$m[[math]::Ceiling($m.Count*0.5)-1],$m[[math]::Ceiling($m.Count*0.95)-1])
}
$records | Group-Object binary | ForEach-Object {Write-Result ("{0}: maximum observed process peak working set {1} MiB" -f $_.Name,($_.Group.peakWorkingSetMiB|Measure-Object -Maximum).Maximum)}
if($GpuMemory){
 $gpuPeaks|Group-Object binary|ForEach-Object {
  Write-Result ("{0}: GPU memory sampled across adapters, {1} readings. Max dedicated {2} MiB, shared {3} MiB, simultaneous total {4} MiB" -f $_.Name,($_.Group.samples|Measure-Object -Sum).Sum,($_.Group.dedicatedMiB|Measure-Object -Maximum).Maximum,($_.Group.sharedMiB|Measure-Object -Maximum).Maximum,($_.Group.simultaneousMiB|Measure-Object -Maximum).Maximum)
 }
}
Write-Host "Evidence: $run"
