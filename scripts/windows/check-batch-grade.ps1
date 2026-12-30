#Requires -Version 7.2
[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-grade-'+[guid]::NewGuid().ToString('N')))
Write-Host "Evidence: $run"
$log="$run\results.txt"
$settings="$run\settings"
$edits=New-Item -ItemType Directory "$run\NefKon Edits"
$hash=@{}
$ids=4301,4333,4335,4345
foreach($id in $ids){
    $orig=Join-Path $PSScriptRoot "..\..\samples\DSC_$id.NEF"
    $hash[$id]=(Get-FileHash -LiteralPath $orig).Hash
    Copy-Item -LiteralPath $orig -Destination $run
    $recipe="$edits\DSC_$id.NEF.toml"
    $lines=@('version = 2','[edits]')
    if($id -eq 4301){
        $lines+=@('ev = 0.75','saturation = 0.5','denoise = 0.25','raw_denoise = 45','rating = 5','label = 7','turns = 2')
    }else{
        $lines+=@('ev = -0.5','saturation = -0.25','denoise = 0.125','raw_denoise = 10','rating = 2','label = 3','turns = 1')
    }
    if($id -eq 4345){$lines+='protected = true'}
    $lines|Set-Content $recipe -Encoding ascii
}
$source=(Get-FileHash "$edits\DSC_4301.NEF.toml").Hash
$protected=(Get-FileHash "$edits\DSC_4345.NEF.toml").Hash
function Check-Grade($ev,$sat,$noise){
    foreach($id in 4333,4335){
        $lines=Get-Content "$edits\DSC_$id.NEF.toml"
        $amount=if($noise -eq 0.25){45}else{10}
        foreach($field in "raw_denoise = $amount","ev = $ev","saturation = $sat","denoise = $noise",'turns = 1','label = 3','rating = 2'){
            if($lines -notcontains $field){throw "$id missing $field"}
        }
    }
    if((Get-FileHash "$edits\DSC_4301.NEF.toml").Hash -ne $source -or
       (Get-FileHash "$edits\DSC_4345.NEF.toml").Hash -ne $protected){throw 'Changed sample or protected recipe'}
}
function Open-GradeTrial {
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$run+'\DSC_4301.NEF"') -WindowStyle Hidden -PassThru
    Wait-ForControl 'RAW 显影*'
}
try{
    Open-GradeTrial
    if(Find-Control '独立保存，手动同步'){Invoke-Control '独立保存，手动同步'}
    Invoke-Control '工具排序…'
    Invoke-Control '下移'
    $orderPath=Join-Path $settings 'preferences.toml'
    $saved=Get-Content -Raw $orderPath
    if($saved -notmatch 'tool_order\s*=\s*\[\s*"Picture",\s*"Basic"'){throw "Order did not change"}
    Invoke-Control '完成排序'
    Invoke-Control '设为调色样片'
    Invoke-Control '编辑(E)'
    Invoke-Control '全选 Ctrl+A'
    Invoke-Control '批量调色…'
    Wait-ForControl '套用到 2 张'
    Invoke-Control '套用到 2 张'
    Check-Grade 0.75 0.5 0.25
    Invoke-Control '批量调色…'
    Invoke-Control '撤销上次批量调色'
    Check-Grade -0.5 -0.25 0.125
    Invoke-Control '批量调色…'
    Invoke-Control '清空参数'
    if((Find-Control '套用到 2 张').Current.IsEnabled){throw 'Empty field selection enabled'}
    $exposure=@(Get-Controls|Where-Object {
        $_.Current.Name -eq '曝光补偿' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.CheckBox'
    })[0]
    $exposure.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Toggle()
    Start-Sleep -Milliseconds 600
    Invoke-Control '套用到 2 张'
    Check-Grade 0.75 -0.25 0.125
}finally{Close-Trial}
try{
    Open-GradeTrial
    Invoke-Control '工具排序…'
    Invoke-Control '恢复默认顺序'
    if((Get-Content -Raw $orderPath) -notmatch 'tool_order\s*=\s*\[\s*"Basic",\s*"Picture"'){throw 'Order did not reset after restart'}
    Check-Grade 0.75 -0.25 0.125
}finally{Close-Trial}
foreach($id in $ids){
    if((Get-FileHash "$run\DSC_$id.NEF").Hash -ne $hash[$id]){throw "Original changed $id"}
}
Write-Result 'PASS tool reorder + reset after restart, RAW denoise, pinned source, two targets, protection, undo, EV-only transfer, framing, review fields and restart.'
