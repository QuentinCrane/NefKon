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
$run=New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-r22-native-ui-'+[guid]::NewGuid().ToString('N')))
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
function Get-Range([string]$name){
    $deadline=(Get-Date).AddSeconds(20)
    do{
        foreach($el in @(Get-Controls|Where-Object {$_.Current.Name -eq $name -and $_.Current.IsEnabled})){
            $p=$null;if($el.TryGetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern,[ref]$p)){return $p}
        }
        Start-Sleep -Milliseconds 150
    }while((Get-Date)-lt$deadline)
    throw "No range control $name"
}
function Set-Range([string]$name,[double]$value){
    $p=Get-Range $name;$p.SetValue($value);Start-Sleep -Milliseconds 650
    Assert-Range $name $value
}
function Assert-Range([string]$name,[double]$value){
    $p=Get-Range $name
    if([math]::Abs($p.Current.Value-$value) -gt 0.01){throw "Range $name got $($p.Current.Value) expected $value"}
    Write-Result "PASS $name = $value"
}
function Start-App {
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=auto --view=single --ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl '*原厂处理系统*'
}
try{
    Start-App
    Click-Action '*原厂优化校准*拍摄时设定*';Click-Action '灵活颜色'
    Click-Action '灵活颜色 · 颜色混合器';Click-Action '启用八色混合器'
    Set-Range '色度' -22
    Click-Action '蓝'
    Set-Range '色相' 17
    Click-Action '红'
    Assert-Range '色度' -22
    Click-Action '灵活颜色 · 颜色混合器'
    Click-Action '灵活颜色 · 颜色分级';Click-Action '启用三向分级'
    Set-Range '色相' 205
    Set-Range '色度' 24
    Click-Action '启用共享混合与平衡'
    Set-Range '混合' 65
    Set-Range '平衡' -20
    Click-Action '阴影'
    Assert-Range '混合' 65
    Assert-Range '平衡' -20
    Click-Action '亮部'
    Assert-Range '混合' 65
    Assert-Range '平衡' -20
    Click-Action '三向'
    Click-Action '中间色调'
    Assert-Range '色相' 205
    Assert-Range '色度' 24
    Assert-Range '混合' 65
    Assert-Range '平衡' -20
    Click-Action '灵活颜色 · 颜色分级'
    Click-Action '灵活颜色 · 色调';Click-Action '启用灵活色调'
    Click-Action '灵活颜色 · 色调'
    $recipe=Join-Path (Join-Path $run 'NefKon Edits') ((Split-Path $raw -Leaf)+'.toml')
    $deadline=(Get-Date).AddSeconds(35)
    $patterns=@('(?m)^native_process = 1\s*$','(?m)^native_picture = 12\s*$','(?s)native_flex_tone\s*=\s*\[\s*0,','(?s)native_flex_mixer\s*=\s*\[\s*0,\s*-22,','(?s)native_flex_grading\s*=\s*\[\s*0,\s*0,\s*0,\s*205,\s*24,','(?s)native_flex_shared\s*=\s*\[\s*65,\s*-20,?\s*\]')
    do{
        if(Test-Path -LiteralPath $recipe){
            $text=Get-Content -LiteralPath $recipe -Raw
            if(@($patterns | Where-Object {$text -notmatch $_}).Count -eq 0){break}
        }
        Start-Sleep -Milliseconds 250
    }while((Get-Date)-lt$deadline)
    if(@($patterns | Where-Object {$text -notmatch $_}).Count -ne 0){throw 'advanced native selections not persisted'}
    Copy-Item -LiteralPath $recipe -Destination (Join-Path $out 'native-UIA-saved.toml')
    Write-Result 'PASS latest, Flexible Color, tone, mixer, grade and shared blending/balance through actual Windows UIA and saved'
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
