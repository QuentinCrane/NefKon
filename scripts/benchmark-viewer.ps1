[CmdletBinding()]
param([string]$Baseline,[ValidateRange(1,500)][int]$Iterations=3,[switch]$FullJpeg,[Parameter(Mandatory)][string]$Candidate,[string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-benchmark'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$photos=New-Item -ItemType Directory -Path (Join-Path $run 'photos')
$names=@('DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF')
foreach($n in $names){Copy-Item -LiteralPath (Join-Path $PSScriptRoot ('..\samples\'+$n)) -Destination $photos}
$edits=New-Item -ItemType Directory -Path (Join-Path $photos 'NefKon Edits')
# Distinct EV markers prevent a stale frame from satisfying the next wait.
@('version = 2','[edits]','ev = 0.50') | Set-Content -Encoding ascii (Join-Path $edits 'DSC_4333.NEF.toml')
if($FullJpeg){Add-Type -AssemblyName System.Drawing}
$raw=Join-Path $photos $names[0];$log=Join-Path $run 'results.txt'
$records=New-Object System.Collections.Generic.List[object]
function WaitVisible($pattern){$end=(Get-Date).AddSeconds(60);while((Get-Date) -lt $end){try{if(Find-Control $pattern){return}}catch{};Start-Sleep -Milliseconds 25};throw "Timeout $pattern"}
function ClickFast($name){$e=Find-Control $name;if(!$e){throw "Missing $name"};$e.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()}
function Result($exe,$iteration,$phase,$timer){$ms=[math]::Round($timer.Elapsed.TotalMilliseconds);$proc.Refresh();$records.Add([pscustomobject]@{binary=$exe;trial=$iteration;phase=$phase;ms=$ms;peakWorkingSetMiB=[math]::Round($proc.PeakWorkingSet64/1MB,1)})}
foreach($iteration in 1..$Iterations){
 foreach($kind in $(if(!$Baseline){'candidate'}elseif($iteration%2 -eq 1){'baseline','candidate'}else{'candidate','baseline'})){
  $path=(Resolve-Path $(if($kind -eq 'baseline'){$Baseline}else{$Candidate})).Path
  $settings=Join-Path $run ("settings-$kind-$iteration")
  try{
   $timer=[Diagnostics.Stopwatch]::StartNew()
   $script:proc=Start-Process -FilePath $path -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
   WaitVisible 'RAW 显影*+0.00 EV*';Result $kind $iteration 'new-process-first-ready' $timer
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
   Close-Trial
  }finally{Close-Trial}
  $records | Export-Csv (Join-Path $run 'timings.csv') -Encoding utf8
 }
}
$records | Group-Object binary,phase | ForEach-Object {
 $m=@($_.Group.ms|Sort-Object)
 Write-Result ("{0}: n={1} p50={2} ms p95={3} ms" -f $_.Name,$m.Count,$m[[math]::Ceiling($m.Count*0.5)-1],$m[[math]::Ceiling($m.Count*0.95)-1])
}
$records | Group-Object binary | ForEach-Object {Write-Result ("{0}: maximum observed process peak working set {1} MiB" -f $_.Name,($_.Group.peakWorkingSetMiB|Measure-Object -Maximum).Maximum)}
Write-Host "Evidence: $run"
