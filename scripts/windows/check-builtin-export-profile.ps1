#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ExePath,
    [string]$Source=(Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$lab=Join-Path (Split-Path $exe) 'nefkon-lab.exe'
$sourceHash=(Get-FileHash -LiteralPath $Source).Hash
$work=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-icc-builtin-'+[guid]::NewGuid().ToString('N')))
$log=Join-Path $work 'results.txt'
$previousRenderer=$env:NEFKON_EXTERNAL_RENDERER
Remove-Item Env:NEFKON_EXTERNAL_RENDERER -ErrorAction SilentlyContinue
function Open-Isolated([string]$photo,[string]$expect){
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=rust --ui=reference --settings-dir "'+$settings+'" "'+$photo+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl $expect
}
function Invoke-BuiltinExport([string]$name) {
    Invoke-Control '导出'
    Wait-ForControl '输出色彩空间'
    $format=@(Get-Controls | Where-Object {$_.Current.Name -eq 'TIFF 16 位'})[-1]
    $pattern=$null
    if($format.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pattern)){
        $pattern.Select()
    }else{
        $format.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
    }
    Wait-ForControl 'LZW 压缩'
    Invoke-Control $name
    Wait-ForControl '转换成片并嵌入标准矩阵/曲线 ICC*'
    Invoke-Control '开始高级导出'
    Wait-ForControl '高级导出完成：1 张，失败 0 张*'
}
try {
    foreach($profile in @(@{Id='p3'; Name='Display P3'},@{Id='adobe-rgb'; Name='Adobe RGB (1998)'})){
        $case=New-Item -ItemType Directory -Path (Join-Path $work $profile.Id)
        $settings=Join-Path $case 'settings'
        $raw=Join-Path $case 'photo.NEF'
        Copy-Item -LiteralPath $Source -Destination $raw
        $icc=Join-Path $case 'expected.icc'
        $iccAgain=Join-Path $case 'expected-restart.icc'
        & $lab builtin-icc $profile.Id $icc
        if($LASTEXITCODE){throw 'Failed to generate expected ICC'}
        & $lab builtin-icc $profile.Id $iccAgain
        if($LASTEXITCODE -or (Get-FileHash $icc).Hash -ne (Get-FileHash $iccAgain).Hash){throw 'Profile identity differed across separate processes'}
        Open-Isolated $raw 'RAW 显影*'
        Invoke-BuiltinExport $profile.Name
        Close-Trial
        $out=Join-Path $case 'NefKon Exports\photo_export.tif'
        if(!(Test-Path -LiteralPath $out)){throw 'No actual advanced-export TIFF'}
        if(Test-Path -LiteralPath (Join-Path $settings 'pending-export.toml')){throw 'Completed queue remained'}
        $baseline=Join-Path $case 'baseline.tif'
        & $lab render-with rust $raw 0 $baseline
        if($LASTEXITCODE){throw 'Independent reference render failed'}
        & $lab verify-icc $baseline $icc $out | Tee-Object -FilePath $log -Append
        if($LASTEXITCODE){throw 'Embedded ICC identity or RGB16 pixels differ'}
        $outHash=(Get-FileHash -LiteralPath $out).Hash
        Open-Isolated $out '*ICC → sRGB*'
        Invoke-BuiltinExport $profile.Name
        Close-Trial
        $roundtrip=Join-Path (Split-Path $out) 'NefKon Exports\photo_export_export.tif'
        & $lab compare $out $roundtrip | Tee-Object -FilePath $log -Append
        if($LASTEXITCODE -or (Get-FileHash -LiteralPath $out).Hash -ne $outHash){throw 'Same-profile no-edit re-export differed'}
        if((Get-FileHash -LiteralPath $raw).Hash -ne $sourceHash){throw 'RAW copy changed'}
        Write-Result "PASS $($profile.Name) real independent export: profile identity, transformed pixels, managed reopen, same-profile roundtrip and source hash."
    }
    if((Get-FileHash -LiteralPath $Source).Hash -ne $sourceHash){throw 'Original source changed'}
} finally {
    Close-Trial
    if($null -ne $previousRenderer){$env:NEFKON_EXTERNAL_RENDERER=$previousRenderer}
    Write-Output "Evidence: $work"
}
