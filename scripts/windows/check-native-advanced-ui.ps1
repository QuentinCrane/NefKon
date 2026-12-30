#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ExePath,
    [Parameter(Mandatory)][string]$WorkerPath,
    [Parameter(Mandatory)][string]$SamplePath,
    [Parameter(Mandatory)][string]$EvidencePath
)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$worker=(Resolve-Path -LiteralPath $WorkerPath).Path
$source=(Resolve-Path -LiteralPath $SamplePath).Path
$out=(Resolve-Path -LiteralPath $EvidencePath).Path
$run=New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-r21-native-ui-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$raw=Join-Path $run (Split-Path $source -Leaf)
$log=Join-Path $out 'native-UIA.log'
Copy-Item -LiteralPath $source -Destination $raw
$hash=(Get-FileHash -LiteralPath $source).Hash
$env:NEFKON_EXTERNAL_RENDERER=$worker
function Find-Action([string]$name){
    foreach($el in @(Get-Controls|Where-Object {$_.Current.Name -like $name -and $_.Current.IsEnabled})){
        foreach($type in @([Windows.Automation.InvokePattern]::Pattern,[Windows.Automation.SelectionItemPattern]::Pattern,[Windows.Automation.TogglePattern]::Pattern)){
            $p=$null;if($el.TryGetCurrentPattern($type,[ref]$p)){return @{action=$p;type=$type}}
        }
    };return $null
}
function Click-Action([string]$name){
    $deadline=(Get-Date).AddSeconds(35)
    do{$a=Find-Action $name;if($a){break};Start-Sleep -Milliseconds 150}while((Get-Date)-lt$deadline)
    if(!$a){throw "No active control: $name; names: $(@(Get-Controls|ForEach-Object {$_.Current.Name}) -join ', ')"}
    switch($a.type.Id){
        ([Windows.Automation.InvokePattern]::Pattern.Id){$a.action.Invoke()}
        ([Windows.Automation.SelectionItemPattern]::Pattern.Id){$a.action.Select()}
        ([Windows.Automation.TogglePattern]::Pattern.Id){$a.action.Toggle()}
    }
    Write-Result "Invoked $name";Start-Sleep -Milliseconds 550
}
function Start-App {
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=auto --view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl '*原厂处理系统*'
}
try{
    Start-App
    Click-Action '*原厂白平衡*拍摄时设定*';Click-Action '晴天'
    Click-Action '原厂色调'
    Click-Action '*原厂处理系统*拍摄时设定*';Click-Action '最新系统'
    Click-Action '*原厂优化校准*拍摄时设定*';Click-Action '标准'
    Click-Action '原厂优化校准高级参数'
    Click-Action '对比度'
    $recipe=Join-Path (Join-Path $run 'NefKon Edits') ((Split-Path $raw -Leaf)+'.toml')
    $deadline=(Get-Date).AddSeconds(35)
    $patterns=@('(?m)^native_wb = 3\s*$','(?m)^native_process = 1\s*$','(?m)^native_picture = 1\s*$','(?m)^native_tint = 0(\.0+)?\s*$','(?m)^native_pc_contrast = 0(\.0+)?\s*$')
    do{
        if(Test-Path -LiteralPath $recipe){
            $text=Get-Content -LiteralPath $recipe -Raw
            if(@($patterns | Where-Object {$text -notmatch $_}).Count -eq 0){break}
        }
        Start-Sleep -Milliseconds 250
    }while((Get-Date)-lt$deadline)
    if(@($patterns | Where-Object {$text -notmatch $_}).Count -ne 0){throw 'advanced native selections not persisted'}
    Copy-Item -LiteralPath $recipe -Destination (Join-Path $out 'native-UIA-saved.toml')
    Write-Result 'PASS native WB, Tint, processing system and contrast selected by actual Windows UIA and saved'
    Close-Trial
    $before=(Get-FileHash -LiteralPath $recipe).Hash
    Start-App
    Start-Sleep -Seconds 4
    $controls=@(Get-Controls | ForEach-Object {$_.Current.Name})
    $controls | Set-Content -LiteralPath (Join-Path $out 'native-UIA-reopened-controls.txt') -Encoding UTF8
    if(!($controls -match '原厂处理系统.*最新系统')){throw 'latest processing system not displayed after reopening'}
    if((Get-FileHash -LiteralPath $recipe).Hash-ne$before){throw 'recipe changed on reopen'}
    if((Get-FileHash -LiteralPath $source).Hash-ne$hash -or (Get-FileHash -LiteralPath $raw).Hash-ne$hash){throw 'original or test RAW changed'}
    Write-Result 'PASS application reopened preserved recipe; original and test RAW unchanged'
    Close-Trial
    $capture=Join-Path $out 'native-controls-reopened-UI.png'
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=auto --view=single --ui=reference --capture-size=1600x1000 --capture-exit --capture-ui "'+$capture+'" --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    if(!$proc.WaitForExit(90000) -or $proc.ExitCode-ne0 -or !(Test-Path -LiteralPath $capture)){throw 'reopened native screenshot failed'}
    Write-Result 'PASS actual reopened screenshot'
} catch {
    Write-Result ("FAIL: "+$_);throw
} finally {
    try{Close-Trial}catch{if($script:proc -and !$script:proc.HasExited){Stop-Process -Id $script:proc.Id}}
    Remove-Item Env:NEFKON_EXTERNAL_RENDERER -ErrorAction SilentlyContinue
    # Only the isolated copy created by this script can be cleaned later.
    $run.FullName | Set-Content -LiteralPath (Join-Path $out 'native-UIA-trial.txt') -Encoding UTF8
}
