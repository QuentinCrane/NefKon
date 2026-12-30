#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$LabPath,[Parameter(Mandatory)][string]$AdapterPath,[Parameter(Mandatory)][string]$HighIsoRaw,[Parameter(Mandatory)][string]$SecondRaw,[Parameter(Mandatory)][string]$GreycardModel,[Parameter(Mandatory)][string]$EvidencePath)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path;$lab=(Resolve-Path -LiteralPath $LabPath).Path;$adapter=(Resolve-Path -LiteralPath $AdapterPath).Path
$src=(Resolve-Path -LiteralPath $HighIsoRaw).Path;$src2=(Resolve-Path -LiteralPath $SecondRaw).Path
$model=(Resolve-Path -LiteralPath $GreycardModel).Path
$modelHash=(Get-FileHash -LiteralPath $model).Hash
if($modelHash-ne'C20AED71A45B2A984570E09D8456C54CE8EFF43A334B54C7EBB480C21518F9BE'){throw 'Unverified Greycard model'}
$out=(New-Item -Type Directory -Force $EvidencePath).FullName
$run=(New-Item -Type Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-native-ai-'+[guid]::NewGuid().ToString('N')))).FullName
$settings=Join-Path $run 'settings';$raw=Join-Path $run 'high.NEF';$second=Join-Path $run 'second.NEF'
Copy-Item -LiteralPath $src -Destination $raw;Copy-Item -LiteralPath $src2 -Destination $second
$hash=(Get-FileHash $src).Hash;$hash2=(Get-FileHash $src2).Hash
$recipe=Join-Path (New-Item -Type Directory (Join-Path $run 'NefKon Edits')).FullName 'high.NEF.toml'
@"
version = 2
[edits]
ai_model = 1
ai_detail = 15
ai_last_amount = 50
"@|Set-Content -LiteralPath $recipe -Encoding utf8
$log=Join-Path $out 'ai.log'
$old=@{trace=$env:NEFKON_AI_TRACE;frames=$env:NEFKON_AI_CAPTURE_DIR;preview=$env:NEFKON_PREVIEW_TRACE;model=$env:NEFKON_AI_GREYCARD_MODEL}
function Start-App([string]$scenario){
 $script:trace=Join-Path $out "$scenario-ai.tsv";$script:preview=Join-Path $out "$scenario-preview.tsv"
 $env:NEFKON_AI_TRACE=$trace;$env:NEFKON_PREVIEW_TRACE=$preview
 $env:NEFKON_AI_CAPTURE_DIR=(New-Item -Type Directory -Force (Join-Path $out "$scenario-frames")).FullName
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=single --ui=studio --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*';Wait-ForControl 'AI 去杂色';Wait-Frame 'high.NEF'
}
function Frame-Rows{if(Test-Path $preview){return @(Get-Content -LiteralPath $preview)}else{return @()}}
function Wait-Frame([string]$name){
 $until=(Get-Date).AddSeconds(50)
 do{$rows=@(Frame-Rows);$request=@($rows|Where-Object {$_ -match '	request	'})|Select-Object -Last 1
   if($request){$f=$request.Split("`t");if($f[3]-eq$name -and @($rows|Where-Object {$_ -like "$($f[0])`t$($f[1])`taccept`t$name`tReady*"}).Count){return}}
   Start-Sleep -Milliseconds 150
 }while((Get-Date)-lt$until)
 throw "No current Ready preview for $name"
}
function Wait-Ai([string]$pattern,[int]$start=0,[int]$seconds=75){
 $until=(Get-Date).AddSeconds($seconds)
 do{
   $lines=@(if(Test-Path -LiteralPath $trace){Get-Content -LiteralPath $trace|Select-Object -Skip $start|Where-Object {$_ -match $pattern}})
   if($lines.Count){return $lines[-1]}
   if($proc.HasExited){throw 'Test app exited'}
   Start-Sleep -Milliseconds 70
 }while((Get-Date)-lt$until)
 throw "AI event not observed $pattern"
}
function Wait-Worker([int]$start){
 $until=(Get-Date).AddSeconds(60)
 do{
   $rows=@(if(Test-Path -LiteralPath $trace){Get-Content -LiteralPath $trace|Select-Object -Skip $start})
   $progress=@($rows|Where-Object {$_ -match 'progress Inference'})
   $tiles=@($progress|Where-Object {$_ -match 'done: [1-9]'})
   if($tiles.Count){return $tiles[-1]}
   # Greycard may expose no tile counts. The second indeterminate inference
   # event is delivered by the actual worker; the initial event is host state.
   if($progress.Count-ge2){return $progress[-1]}
   if(@($rows|Where-Object {$_ -match 'commit complete|failed:'}).Count){throw 'Worker did not stay active for cancellation'}
   Start-Sleep -Milliseconds 60
 }while((Get-Date)-lt$until)
 throw 'Real worker progress was not observed'
}
function Ai-Off{
 if((Get-Content -LiteralPath $recipe -Raw)-match '(?m)^ai_denoise[ ]*=[ ]*[1-9]'){throw 'Unexpected AI commit'}
}
function Tile-Start{
 $start=if(Test-Path -LiteralPath $trace){@(Get-Content -LiteralPath $trace).Count}else{0}
 Invoke-Control 'AI 去杂色'
 $line=Wait-Ai 'request model=1 amount=50' $start
 Write-Result "PASS Greycard request: $line"|Out-Host
 $line=Wait-Worker $start
 Write-Result "PASS real AI worker progress: $line"|Out-Host
 return $start
}
$monitor=$null
try{
 $nvidia=Get-Command nvidia-smi -ErrorAction SilentlyContinue
 if($nvidia){
   $gpuLog=Join-Path $out 'gpu-total.csv'
   $monitor=Start-Process -FilePath $nvidia.Source -ArgumentList ('--query-gpu=timestamp,utilization.gpu,memory.used,memory.total --format=csv,noheader,nounits -lms 250 -f "'+$gpuLog+'"') -PassThru -WindowStyle Hidden
 }
 & $lab provider-register $adapter (Join-Path $settings 'preferences.toml');if($LASTEXITCODE){throw 'Provider registration failed'}
 # Every process is hidden and owns only temporary RAW copies/settings.
 Start-App 'cancel'
 Wait-ForControl '本地外部显影'
 $start=Tile-Start;Invoke-Control '取消';[void](Wait-Ai 'cancel pending' $start 10)
 Wait-ForControl '本地外部显影';Ai-Off
 Invoke-Control '照片 second.NEF';Wait-Frame 'second.NEF'
 Invoke-Control '照片 high.NEF';Wait-Frame 'high.NEF';Ai-Off
 if((Get-Content -LiteralPath $trace -Raw)-match 'commit complete'){throw 'Cancelled AI stale commit'}
 Write-Result 'PASS explicit cancellation, switch, return, no obsolete output/recipe'
 $start=Tile-Start
 Invoke-Control '照片 second.NEF';Wait-Frame 'second.NEF'
 Invoke-Control '照片 high.NEF';Wait-Frame 'high.NEF';Ai-Off
 if((Get-Content -LiteralPath $trace -Raw)-match 'commit complete'){throw 'Switch-cancel AI stale commit'}
 Write-Result 'PASS switching during real inference cancels obsolete generation'
 Close-Trial
 $retryModel=Join-Path $run 'missing-greycard.onnx'
 $env:NEFKON_AI_GREYCARD_MODEL=$retryModel
 Start-App 'failure'
 Invoke-Control 'AI 去杂色';[void](Wait-Ai '	failed' 0 25);Wait-ForControl '重试';Ai-Off
 Write-Result 'PASS missing model leaves recipe off, retry appears'
 # Restore only a private temporary model copy at the missing path and
 # use the actual UI Retry, without restarting or changing user runtime.
 Copy-Item -LiteralPath $model -Destination $retryModel
 if((Get-FileHash $retryModel).Hash-ne$modelHash){throw 'Retry model copy mismatch'}
 $start=@(Get-Content -LiteralPath $trace).Count
 Invoke-Control '重试'
 [void](Wait-Ai 'request model=1 amount=50' $start)
 [void](Wait-Worker $start)
 [void](Wait-Ai 'commit complete' $start 100)
 $ready=Wait-Ai 'ready model=1 amount=50.*Greycard AI' $start
 Wait-ForControl 'AI 去杂色强度'
 $until=(Get-Date).AddSeconds(10)
 do{if((Get-Content -LiteralPath $recipe -Raw)-match '(?m)^ai_denoise[ ]*=[ ]*50[ ]*\r?$'){break};Start-Sleep -Milliseconds 100}while((Get-Date)-lt$until)
 if((Get-Content -LiteralPath $recipe -Raw)-notmatch '(?m)^ai_denoise[ ]*=[ ]*50[ ]*\r?$'){throw 'Completed AI amount not persisted'}
 Write-Result "PASS recovery complete and actual Greycard selected: $ready"
 $sl=Find-Control 'AI 去杂色强度';$p=$null
 if($sl.TryGetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern,[ref]$p)){
    $before=@(Get-Content -LiteralPath $trace).Count;$p.SetValue(70)
    [void](Wait-Ai 'progress Cached' $before 20);[void](Wait-Ai 'ready model=1 amount=70.*Greycard AI' $before 20)
    Write-Result 'PASS cached strength adjustment did not rerun inference'
 }
 Invoke-Control 'AI 去杂色';[void](Wait-Ai 'ready AI off' 0 35);Wait-Frame 'high.NEF';Wait-ForControl '本地外部显影';Ai-Off
 Write-Result 'PASS AI off restores native provider and clears amount'
 if((Get-FileHash $model).Hash-ne$modelHash -or (Get-FileHash $src).Hash-ne$hash -or (Get-FileHash $raw).Hash-ne$hash -or (Get-FileHash $src2).Hash-ne$hash2 -or (Get-FileHash $second).Hash-ne$hash2){throw 'Raw source changed'}
 Write-Result 'ALL_NATIVE_AI_SYSTEM_PASS'
}finally{
 if($monitor -and !$monitor.HasExited){Stop-Process -Id $monitor.Id}
 try{Close-Trial}catch{if($script:proc -and !$script:proc.HasExited){Stop-Process -Id $script:proc.Id}}
 $env:NEFKON_AI_TRACE=$old.trace;$env:NEFKON_AI_CAPTURE_DIR=$old.frames;$env:NEFKON_PREVIEW_TRACE=$old.preview;$env:NEFKON_AI_GREYCARD_MODEL=$old.model
 $run|Set-Content -LiteralPath (Join-Path $out 'trial-path.txt') -Encoding utf8
}
exit 0
