[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),[switch]$RawBatch,[string]$PreviousExePath)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$currentExe=$exe
if($PreviousExePath){
    $exe=(Resolve-Path -LiteralPath $PreviousExePath).Path
    Write-Host "Create queue with $exe and resume with $currentExe"
}
$root=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-interrupt-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $root 'settings'
$photos=New-Item -ItemType Directory -Path (Join-Path $root '照片')
$log=Join-Path $root 'results.txt'
$queue=Join-Path $settings $(if($RawBatch){'pending-raw.toml'}else{'pending-export.toml'})
$out=Join-Path $photos 'NefKon Exports'
$names=@('DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF')
foreach($name in $names){
 Copy-Item -LiteralPath (Join-Path $PSScriptRoot ('..\..\samples\'+$name)) -Destination $photos
}
$raw=Join-Path $photos 'DSC_4301.NEF'
try{
 if($RawBatch){
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl 'RAW 显影*'
    Invoke-Control '批量导出与复制调整'
    Wait-ForControl '批量 JPEG'
    $button=Find-Control '批量 JPEG'
 }else{
    Start-Trial
    Invoke-Control '导出'
    Invoke-Control '导出当前筛选全部'
    Invoke-Control '流水号'
    Wait-ForControl '共 4 张*0001.jpg*'
    $button=Find-Control '开始高级导出'
 }
 $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
 $deadline=(Get-Date).AddSeconds(35)
 while(!(Test-Path -LiteralPath $queue) -or !(Select-String -LiteralPath $queue -SimpleMatch '# done 1' -Quiet)){
  if($proc.HasExited -or (Get-Date) -gt $deadline){throw 'First commit never arrived'}
  Start-Sleep -Milliseconds 20
 }
 # Kill only the test process created above with isolated settings.
 $proc.Kill()
 if(!$proc.WaitForExit(10000)){throw 'Test process still running'}
 $first=Join-Path $out $(if($RawBatch){'DSC_4301_+0.00EV.jpg'}else{'0001.jpg'})
 $hash=(Get-FileHash -LiteralPath $first).Hash
 if(@(Get-ChildItem $out -Filter '*.jpg').Count -ne 1){throw 'Missed the interruption window'}
 if($RawBatch){
    # The original batch must keep the edits at enqueue time.
    $edits=Join-Path $photos 'NefKon Edits'
    [void][IO.Directory]::CreateDirectory($edits)
    @('version = 2','[edits]','ev = 1.0')|Set-Content -LiteralPath "$edits\DSC_4345.NEF.toml" -Encoding ascii
 }
 $exe=$currentExe
 Start-Trial
 if($RawBatch){
    Invoke-Control '编辑(E)'
    Wait-ForControl '上批剩余 3 张*'
 }else{
    Invoke-Control '导出'
    Wait-ForControl '高级导出剩余 3 张*'
 }
 if(@(Get-ChildItem $out -Filter '*.jpg').Count -ne 1){throw 'Unexpected automatic restart'}
 if($RawBatch){
    Invoke-Control '重试未完成项'
    $deadline=(Get-Date).AddSeconds(90)
    while(Test-Path -LiteralPath $queue){
        if($proc.HasExited -or (Get-Date) -gt $deadline){throw 'Pending RAW queue did not finish'}
        Start-Sleep -Milliseconds 250
    }
    foreach($name in $names){
        $stem=[IO.Path]::GetFileNameWithoutExtension($name)
        if(!(Test-Path -LiteralPath "$out\${stem}_+0.00EV.jpg")){throw "Wrong output or changed edits: $name"}
    }
 }else{
    Invoke-Control '重试高级导出剩余项'
    Wait-ForControl '高级导出完成：3 张，失败 0 张*'
    foreach($n in 1..4){
        if(!(Test-Path -LiteralPath (Join-Path $out ('{0:d4}.jpg' -f $n)))){throw "Missing file $n"}
    }
 }
 if((Test-Path -LiteralPath $queue) -or (Get-FileHash -LiteralPath $first).Hash -ne $hash -or @(Get-ChildItem $out -Filter '*.jpg').Count -ne 4){throw 'Unexpected recovery result'}
 Write-Result 'PASS forced exit after first Z30 JPEG, three pending, manual recovery, four unique outputs, first hash unchanged.'
}finally{Close-Trial;Write-Host "Test directory: $root"}
