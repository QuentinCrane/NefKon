#Requires -Version 7.2
[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$ExePath,
 [ValidateSet('Complete','Cancel','Failure')][string]$Scenario='Complete'
)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-ai-flow-'+$Scenario+'-'+[guid]::NewGuid().ToString('N')))
$settings="$run\settings";$log="$run\results.txt";$trace="$run\trace.tsv"
$captures=New-Item -ItemType Directory "$run\screenshots"
$src=(Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..\target\Adobe-Reference\inputs\DKAMERA_Z30_ISO6400.NEF')).Path
$raw=Join-Path $run 'public.NEF';Copy-Item -LiteralPath $src -Destination $raw
$hash=(Get-FileHash -LiteralPath $raw).Hash
$recipe=Join-Path $run 'NefKon Edits\public.NEF.toml'
$oldTrace=$env:NEFKON_AI_TRACE;$oldCapture=$env:NEFKON_AI_CAPTURE_DIR;$oldModel=$env:NEFKON_AI_MODEL
$env:NEFKON_AI_TRACE=$trace
$env:NEFKON_AI_CAPTURE_DIR=$captures.FullName
if($Scenario-eq'Failure'){$env:NEFKON_AI_MODEL="$run\deliberately-missing.onnx"}
function Trace-Matches($pattern){if(Test-Path $trace){return @(Get-Content $trace|Where-Object {$_ -match $pattern})};return @()}
function Wait-Trace($pattern,$seconds=75){$deadline=(Get-Date).AddSeconds($seconds);do{$rows=@(Trace-Matches $pattern);if($rows.Count){return $rows[-1]};if($proc.HasExited){throw 'App exited during AI workflow'};Start-Sleep -Milliseconds 120}while((Get-Date)-lt$deadline);throw "AI trace not observed: $pattern"}
function Wait-Recipe($pattern){$deadline=(Get-Date).AddSeconds(10);do{if((Test-Path $recipe) -and (Get-Content -LiteralPath $recipe -Raw) -match $pattern){return};Start-Sleep -Milliseconds 150}while((Get-Date)-lt$deadline);throw "Recipe did not contain: $pattern"}
try {
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*'
 Wait-ForControl 'AI 去杂色'
 if(Test-Path $recipe){throw 'Fresh test unexpectedly has saved editing recipe'}
 Invoke-Control 'AI 去杂色'
 $line=Wait-Trace 'request model=0 amount=50';Write-Result "PASS first checkbox triggered $line"
 if($Scenario-eq'Failure'){
   Wait-Trace '\tfailed' 20|Out-Null;Wait-ForControl '重试'
   if((Test-Path $recipe) -and (Get-Content $recipe -Raw) -match 'ai_denoise\s*=\s*[1-9]'){throw 'Failed AI unexpectedly committed'}
   Write-Result 'PASS missing model leaves the original recipe untouched and Retry appears.'
 }else{
   $line=Wait-Trace 'Inference \{ done: [1-9][0-9]*, total: Some\('
   Write-Result "PASS actual worker tile progress $line"
   if($Scenario-eq'Cancel'){
     Invoke-Control '取消'
     Wait-Trace 'cancel pending' 10|Out-Null
     Start-Sleep -Seconds 2
     if(@(Trace-Matches 'commit complete').Count){throw 'Cancelled result was committed'}
     if((Test-Path $recipe) -and (Get-Content $recipe -Raw) -match 'ai_denoise\s*=\s*[1-9]'){throw 'Cancelled AI recipe saved'}
     Write-Result 'PASS cancellation left the original edit unchanged and no stale ready commit.'
   }else{
     Wait-Trace 'commit complete'|Out-Null
     $ready=Wait-Trace 'ready model=0 amount=50.*RawNIND AI'
     Wait-Recipe 'ai_denoise\s*=\s*50'
     Write-Result "PASS completed actual RawNIND, atomic commit: $ready"
     Wait-ForControl 'AI 去杂色强度'
     Write-Result 'PASS strength control becomes available after complete result.'
     $sl=Find-Control 'AI 去杂色强度';$range=$null
     if($sl.TryGetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern,[ref]$range)){
       $range.SetValue(70)
       Wait-Trace 'request model=0 amount=70'|Out-Null
       Wait-Trace 'progress Cached'|Out-Null
       Wait-Trace 'ready model=0 amount=70.*RawNIND AI'|Out-Null
       Wait-Recipe 'ai_denoise\s*=\s*70'
       Write-Result 'PASS strength change reused completed model cache.'
     }else{Write-Result 'NOT TESTED: control does not expose RangeValue to UIA; use real mouse or model cache benchmark.'}
     $before=if(Test-Path $recipe){Get-Content $recipe -Raw}else{''}
     $amount=[regex]::Match($before,'ai_denoise\s*=\s*(\d+)').Groups[1].Value
     Invoke-Control 'AI 去杂色';Wait-Trace 'ready AI off'|Out-Null;Wait-Recipe '(?ms)\A(?!.*^\s*ai_denoise\s*=\s*[1-9])'
     Wait-Recipe ("ai_last_amount\s*=\s*"+$amount)
     Write-Result 'PASS off restored original/no-AI and remembered previous amount.'
     Invoke-Control 'AI 去杂色'
     Wait-Recipe ('ai_denoise\s*=\s*'+$amount)
     Write-Result 'PASS re-enable restores the remembered amount.'
   }
 }
 if((Get-FileHash -LiteralPath $raw).Hash-ne$hash -or (Get-FileHash -LiteralPath $src).Hash-ne$hash){throw 'Source RAW changed'}
 Write-Result 'PASS RAW source and copied input byte-identical.'
}catch{Write-Result ("FAIL: "+$_);throw}finally{
 try{Close-Trial}catch{Write-Warning $_;if($script:proc -and !$script:proc.HasExited){Stop-Process -Id $script:proc.Id}}
 if([string]::IsNullOrEmpty($oldTrace)){Remove-Item Env:NEFKON_AI_TRACE -ErrorAction SilentlyContinue}else{$env:NEFKON_AI_TRACE=$oldTrace}
 if([string]::IsNullOrEmpty($oldCapture)){Remove-Item Env:NEFKON_AI_CAPTURE_DIR -ErrorAction SilentlyContinue}else{$env:NEFKON_AI_CAPTURE_DIR=$oldCapture}
 if([string]::IsNullOrEmpty($oldModel)){Remove-Item Env:NEFKON_AI_MODEL -ErrorAction SilentlyContinue}else{$env:NEFKON_AI_MODEL=$oldModel}
 Write-Host "Evidence: $run"
}