#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$PhotoPath,[Parameter(Mandatory)][string]$EvidencePath)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$source=(Resolve-Path -LiteralPath $PhotoPath).Path
$case=(New-Item -ItemType Directory (Join-Path (New-Item -ItemType Directory -Force $EvidencePath).FullName ('renderer-'+[guid]::NewGuid().ToString('N')))).FullName
$photo=Join-Path $case (Split-Path $source -Leaf)
Copy-Item -LiteralPath $source -Destination $photo
$sourceHash=(Get-FileHash -LiteralPath $source).Hash
$settingsDir=Join-Path $case 'settings'
$choice=Join-Path $settingsDir 'windows-display-backend.txt'
$defaultChoice=Join-Path $env:LOCALAPPDATA 'NefKon\windows-display-backend.txt'
$defaultHash=if(Test-Path -LiteralPath $defaultChoice){(Get-FileHash -LiteralPath $defaultChoice).Hash}else{$null}
$log=Join-Path $case 'display-renderer.log'
function Start-App([string]$Run,[switch]$OpenSettings,[switch]$Fallback) {
    $start=[Diagnostics.ProcessStartInfo]::new($exe);$start.UseShellExecute=$false;$start.WorkingDirectory=Split-Path $exe
    foreach($name in @('WGPU_BACKEND','WGPU_POWER_PREF','NEFKON_WGPU_FALLBACK')){[void]$start.Environment.Remove($name)}
    $script:trace=Join-Path $case "$Run-start.tsv"
    $start.Environment['NEFKON_STARTUP_TRACE']=$trace
    if($Fallback){$start.Environment['NEFKON_WGPU_FALLBACK']='dx12'}
    $arguments=@('--engine=rust','--view=single','--ui=studio','--window-size=1500x900','--settings-dir',$settingsDir)
    if($OpenSettings){$arguments+=@('--settings')}
    $arguments+=@($photo);foreach($a in $arguments){[void]$start.ArgumentList.Add($a)}
    $script:proc=[Diagnostics.Process]::Start($start)
    if($OpenSettings){Wait-ForControl '查找设置'}else{Wait-ForControl '照片画布，点击切换原尺寸'}
}
function Assert-Backend([string]$Expected){
    $lines=@(Get-Content -LiteralPath $script:trace)
    $row=@($lines|Where-Object {$_ -like "*display renderer=$Expected device=*"})
    if(!$row.Count){throw "Expected actual $Expected adapter in $script:trace"}
    Write-Result ($row[-1] -replace '^\d+\t','')
}
function Open-Renderer {
    Wait-ForControl '查找设置';Invoke-Control '查找设置'
    $box=@(Get-Controls|Where-Object {$_.Current.Name-eq'查找设置'-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Edit'})|Select-Object -First 1
    if(!$box){throw 'Settings search edit not found'}
    $box.SetFocus();$box.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue('Vulkan')
    Start-Sleep -Milliseconds 500
    @(Get-Controls|ForEach-Object { "{0} | {1}" -f $_.Current.Name,$_.Current.ControlType.ProgrammaticName })|Set-Content -LiteralPath (Join-Path $case 'search-tree.txt') -Encoding utf8
    $current=@(Get-Controls|Where-Object {$_.Current.Name-eq'查找设置'-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Edit'})|Select-Object -First 1
    if($current){Write-Result ('search value: '+$current.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).Current.Value)}
    Wait-ForControl '*图形渲染*'
    Invoke-Control '*图形渲染*';Wait-ForControl 'Vulkan'
}
function Assert-Choice([string]$Expected){
    $until=(Get-Date).AddSeconds(10)
    do { if((Test-Path -LiteralPath $choice)-and(Get-Content -LiteralPath $choice -Raw).Trim()-eq$Expected){return};Start-Sleep -Milliseconds 150 }while((Get-Date)-lt$until)
    throw "Expected persisted $Expected"
}
try {
    Start-App 'default' -OpenSettings;Assert-Backend 'DirectX 12';Open-Renderer
    Start-Sleep -Milliseconds 600
    $before=Find-Control 'Vulkan';Write-Result ('Vulkan before: '+$before.Current.ControlType.ProgrammaticName+' offscreen='+$before.Current.IsOffscreen+' bounds='+$before.Current.BoundingRectangle)
    Invoke-Control 'Vulkan';Start-Sleep -Milliseconds 800
    @(Get-Controls|ForEach-Object { "{0} | {1} | {2}" -f $_.Current.Name,$_.Current.ControlType.ProgrammaticName,$_.Current.IsOffscreen })|Set-Content -LiteralPath (Join-Path $case 'after-choice-tree.txt') -Encoding utf8
    $after=Find-Control 'Vulkan';Write-Result ('Vulkan after: '+$after.Current.ControlType.ProgrammaticName+' offscreen='+$after.Current.IsOffscreen+' bounds='+$after.Current.BoundingRectangle)
    if(Find-Control '*图形设置异常*'){Write-Result 'Renderer setting error visible'}
    Assert-Choice 'vulkan';Assert-Backend 'DirectX 12';Close-Trial
    Start-App 'selected' -OpenSettings;Assert-Backend 'Vulkan';Open-Renderer;Close-Trial
    Start-App 'fallback-child' -Fallback;Assert-Backend 'DirectX 12';Assert-Choice 'vulkan';Close-Trial
    Start-App 'reset' -OpenSettings;Assert-Backend 'Vulkan';Wait-ForControl '恢复默认';Invoke-Control '恢复默认';Assert-Choice 'dx12';Close-Trial
    Start-App 'default-again';Assert-Backend 'DirectX 12';Close-Trial
    $after=if(Test-Path -LiteralPath $defaultChoice){(Get-FileHash -LiteralPath $defaultChoice).Hash}else{$null}
    if($defaultHash-ne$after-or(Get-FileHash -LiteralPath $source).Hash-ne$sourceHash-or(Get-FileHash -LiteralPath $photo).Hash-ne$sourceHash){throw 'Default profile or source changed'}
    Write-Result 'PASS settings UI persists Vulkan for the isolated profile, actual next startup uses Vulkan, fallback-child DX12 retains requested choice, reset returns DX12 and source/default unchanged.'
}finally{
    if($script:proc-and!$script:proc.HasExited){Close-Trial}
    # A pre-creator fallback may relaunch. Close only children with our exact
    # executable and unique isolated settings path; never another user window.
    try {
        foreach($app in (Get-CimInstance Win32_Process -Filter "Name='nefkon.exe'" -ErrorAction Stop|Where-Object {$_.ExecutablePath-eq$exe-and$_.CommandLine.Contains($settingsDir)})){
            $script:proc=Get-Process -Id $app.ProcessId -ErrorAction SilentlyContinue
            if($script:proc-and!$script:proc.HasExited){Close-Trial}
        }
    } catch { Write-Warning "Isolated fallback process inspection unavailable: $_" }
}
Write-Host "Evidence: $case"
