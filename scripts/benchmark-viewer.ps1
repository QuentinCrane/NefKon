[CmdletBinding()]
param([Parameter(Mandatory)][string]$Baseline,[Parameter(Mandatory)][string]$Candidate,[string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-benchmark'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$photos=New-Item -ItemType Directory -Path (Join-Path $run 'photos')
$names=@('DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF')
foreach($n in $names){Copy-Item -LiteralPath (Join-Path $PSScriptRoot ('..\samples\'+$n)) -Destination $photos}
$raw=Join-Path $photos $names[0];$log=Join-Path $run 'results.txt'
$records=New-Object System.Collections.Generic.List[object]
function WaitVisible($pattern){$end=(Get-Date).AddSeconds(60);while((Get-Date) -lt $end){try{if(Find-Control $pattern){return}}catch{};Start-Sleep -Milliseconds 25};throw "Timeout $pattern"}
function ClickFast($name){$e=Find-Control $name;if(!$e){throw "Missing $name"};$e.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()}
function Result($exe,$iteration,$phase,$timer){$records.Add([pscustomobject]@{binary=$exe;trial=$iteration;phase=$phase;ms=[math]::Round($timer.Elapsed.TotalMilliseconds)})}
foreach($iteration in 1..3){
 foreach($kind in $(if($iteration%2 -eq 1){'baseline','candidate'}else{'candidate','baseline'})){
  $path=(Resolve-Path $(if($kind -eq 'baseline'){$Baseline}else{$Candidate})).Path
  $settings=Join-Path $run ("settings-$kind-$iteration")
  try{
   $timer=[Diagnostics.Stopwatch]::StartNew()
   $script:proc=Start-Process -FilePath $path -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
   WaitVisible 'RAW 显影*';Result $kind $iteration 'new-process-first-ready' $timer
   foreach($step in @(@('DSC_4333.NEF','first-switch'),@('DSC_4301.NEF','revisit-1'),@('DSC_4333.NEF','revisit-2'),@('DSC_4301.NEF','revisit-3'))){
    Start-Sleep -Milliseconds 200
    # Invoke returns before the next frame. Wait for current filename and confirmed ready status.
    $timer.Restart();ClickFast ('照片 '+$step[0])
    Start-Sleep -Milliseconds 50
    WaitVisible 'RAW 显影*';Result $kind $iteration $step[1] $timer
   }
   $timer.Restart();ClickFast '100% 原尺寸';WaitVisible 'RAW 显影*原尺寸纹理*';Result $kind $iteration 'native-100-ready' $timer
   Close-Trial
  }finally{Close-Trial}
  $records | Export-Csv (Join-Path $run 'timings.csv') -NoTypeInformation -Encoding utf8
 }
}
$records | Group-Object binary,phase | ForEach-Object {$m=@($_.Group.ms|Sort-Object); Write-Result ("{0}: median {1} ms; trials {2}" -f $_.Name,$m[1],($m -join ', '))}
Write-Host "Evidence: $run"
