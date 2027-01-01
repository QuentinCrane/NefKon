#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$EvidencePath,
      [Parameter(Mandatory)][string[]]$Photos,[ValidateSet('CPU','CUDA')][string]$Backend='CPU')
$ErrorActionPreference='Stop'
if($Photos.Count -lt 4){throw 'Supply four isolated/readable photos'}
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$case=(New-Item -ItemType Directory (Join-Path (New-Item -Type Directory -Force $EvidencePath).FullName ('speed-'+[guid]::NewGuid().ToString('N')))).FullName
$log=Join-Path $case 'smart-speed-ui.log';$settings=Join-Path $case 'settings';$copies=@();$hashes=@{}
foreach($source in $Photos){$src=(Resolve-Path -LiteralPath $source).Path;$dst=Join-Path $case (Split-Path $src -Leaf);if(Test-Path -LiteralPath $dst){throw 'Duplicate fixture name'};Copy-Item -LiteralPath $src -Destination $dst;$hashes[$src]=(Get-FileHash -LiteralPath $src).Hash;$hashes[$dst]=$hashes[$src];$copies+=$dst}
function OpenMasks {
 if(Find-Control '识别照片对象'){return}
 if(Find-Control '蒙版工具'){Invoke-Control '蒙版工具'}elseif(Find-Control '蒙版'){Invoke-Control '蒙版'}else{
  if(!(Find-Control '搜索调整工具')){Invoke-Control '搜索工具';Wait-ForControl '搜索调整工具'}
  (Find-Control '搜索调整工具').GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue('蒙版');Wait-ForControl '蒙版工具';Invoke-Control '蒙版工具'
 }
 Wait-ForControl '识别照片对象'
}
function WorkerChildren {
 try { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($proc.Id)" -ErrorAction Stop | Where-Object {$_.Name -like 'python*' -and $_.CommandLine -like '*--session-root*'} | Select-Object ProcessId,Name) }catch { @() }
}
function Recognize([string]$photo,[string]$kind){
 if($photo -ne $copies[0] -or $script:selected){Invoke-Control ('照片 '+(Split-Path $photo -Leaf));$script:selected=$true}
 OpenMasks;Invoke-Control $Backend
 $sw=[Diagnostics.Stopwatch]::StartNew();Invoke-Control '识别照片对象';
 $deadline=(Get-Date).AddSeconds(120);do{$label=Find-Control "*$kind*推理*";if($label){break};Start-Sleep -Milliseconds 100}until((Get-Date)-gt$deadline)
 if(!$label){throw "Expected $kind recognition on $(Split-Path $photo -Leaf)"}
 $sw.Stop();$status=Find-Control '已识别*区域*';$workers=@(WorkerChildren)
 $line=[pscustomobject]@{photo=Split-Path $photo -Leaf;kind=$kind;uiLabel=$label.Current.Name;hostStatus=if($status){$status.Current.Name}else{''};observedMs=[math]::Round($sw.Elapsed.TotalMilliseconds);workerPids=@($workers.ProcessId)}
 Write-Result ($line|ConvertTo-Json -Compress)
 $script:observations+=$line
}
$script:observations=@();$script:selected=$false
$proc=Start-Process -FilePath $exe -ArgumentList ('--engine=rust --view=single --ui=studio --adjustments=workshop --settings-dir "'+$settings+'" "'+$copies[0]+'"') -WindowStyle Hidden -PassThru
try{
 Wait-ForControl '照片画布，点击切换原尺寸'
 Recognize $copies[0] '冷会话';Recognize $copies[1] '复用会话';Recognize $copies[2] '复用会话'
 $first=@($script:observations[0].workerPids);$second=@($script:observations[1].workerPids);$third=@($script:observations[2].workerPids)
 if($first.Count -gt 0 -and ($first[0] -ne $second[0] -or $first[0] -ne $third[0])){throw 'Warm requests did not retain worker PID'}
 Invoke-Control ('照片 '+(Split-Path $copies[0] -Leaf));OpenMasks;Invoke-Control '识别照片对象';Wait-ForControl '已使用当前照片的识别结果';Write-Result 'PASS recent-photo cached analysis reused without another inference.'
 Start-Sleep -Seconds 18
 $idle=@(WorkerChildren);if($idle.Count -gt 0){throw 'Persistent worker survived beyond idle TTL'}
 if($first.Count -gt 0){Write-Result 'PASS observed worker PID reclaimed after 18s idle.'}else{Write-Result 'Worker PID was not observable; next cold request still verifies idle behavior.'}
 Recognize $copies[3] '冷会话'
 foreach($path in $hashes.Keys){if((Get-FileHash -LiteralPath $path).Hash -ne $hashes[$path]){throw 'Source modified'}}
 $script:observations | ConvertTo-Json -Depth 5|Set-Content -Encoding UTF8 (Join-Path $case 'result.json')
 Write-Result 'PASS actual UI cold/warm, recent-photo reuse, idle recovery and original hashes.'
}finally{if(!$proc.HasExited){Close-Trial}}
Write-Host "Evidence: $case"