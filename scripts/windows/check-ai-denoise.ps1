#Requires -Version 7.2
[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'), [ValidateSet(0,1,2)][int]$Model=1)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-ai-'+[guid]::NewGuid().ToString('N')))
$settings="$run\settings";$log="$run\results.txt"; $edits=New-Item -ItemType Directory "$run\NefKon Edits"
$src=(Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..\samples\DSC_4356.NEF')).Path
$raw=Join-Path $run 'DSC_4356.NEF'; Copy-Item -LiteralPath $src -Destination $raw
$hash=(Get-FileHash -LiteralPath $raw).Hash
$recipe=Join-Path $edits 'DSC_4356.NEF.toml'; @('version = 2','[edits]','ai_denoise = 50',"ai_model = $Model",'ai_detail = 15') | Set-Content -LiteralPath $recipe -Encoding ascii
function Open-AiTrial {
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    $deadline=(Get-Date).AddSeconds(100)
    $expected=@('RawNIND AI','Greycard AI','Nonlocal AI')[$Model]
    while((Get-Date) -lt $deadline){
        $proc.Refresh(); if($proc.HasExited){throw 'App exited before AI render'}
        if(@(Get-Controls|ForEach-Object {$_.Current.Name}|Where-Object {$_ -match [regex]::Escape($expected)}).Count){return}
        Start-Sleep -Milliseconds 500
    }
    $names=@(Get-Controls|ForEach-Object {$_.Current.Name});$names|Write-Host;throw "Not found after 100s: $expected"
}
try {
    Open-AiTrial
    Start-Sleep -Seconds 2
    $controls=@(Get-Controls|ForEach-Object {$_.Current.Name})
    $controls | Where-Object {$_ -match 'Nonlocal|Greycard|去杂色|RawNIND|RAW 显影|推理|失败'} | Write-Host
    $expected=@('RawNIND AI','Greycard AI','Nonlocal AI')[$Model]
    if(!($controls | Where-Object {$_ -match [regex]::Escape($expected)})){throw "Actual model render not confirmed: $expected"}
    # This trial proves the renderer status; selectors may be in a collapsed panel.
    if($controls | Where-Object {$_ -match 'AI inference failed|AI runtime unavailable|AI model unavailable'}){throw 'AI runtime error'}
    Write-Result 'Actual renderer provider status confirmed in isolated Windows UI.'
}finally{Close-Trial}
if((Get-FileHash -LiteralPath $raw).Hash -ne $hash){throw 'Original changed'}
if((Get-FileHash -LiteralPath $src).Hash -ne $hash){throw 'Source changed'}
if((Get-Content -LiteralPath $recipe -Raw) -notmatch ("ai_model\s*=\s*$Model")){throw 'Model selection not retained'}
Write-Result 'PASS copied RAW and model recipe intact.'
Write-Host "Evidence: $run"
