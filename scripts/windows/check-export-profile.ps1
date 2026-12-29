#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$OutputProfile,
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [string]$Source=(Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$lab=Join-Path (Split-Path $exe) 'nefkon-lab.exe'
$profile=(Resolve-Path -LiteralPath $OutputProfile).Path
$profileHash=(Get-FileHash -LiteralPath $profile).Hash
$sourceHash=(Get-FileHash -LiteralPath $Source).Hash
$work=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-icc-'+[guid]::NewGuid().ToString('N')))
$log=Join-Path $work 'results.txt'
$settings=Join-Path $work 'settings'
$raw=Join-Path $work '测试.NEF'
Copy-Item -LiteralPath $Source -Destination $raw
$invalid=Join-Path $work '无效.icc'
[IO.File]::WriteAllBytes($invalid, [byte[]](1,2,3,4))
$out=Join-Path $work 'NefKon Exports\测试_export.tif'
$queue=Join-Path $settings 'pending-export.toml'
function Set-ProfilePath([string]$path) {
    Invoke-Control '导出'
    Wait-ForControl '转换到自选 RGB 配置'
    # A quick-export button in the main workspace has the same title. Use
    # the format selector in the topmost (advanced export) dialog.
    $format=@(Get-Controls | Where-Object {$_.Current.Name -eq 'TIFF 16 位'})[-1]
    $pattern=$null
    if($format.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pattern)){
        $pattern.Select()
    } else {
        $format.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
    }
    Wait-ForControl 'LZW 压缩'
    Invoke-Control '转换到自选 RGB 配置'
    Wait-ForControl '输出 ICC 文件路径'
    $inputBox=Find-Control '输出 ICC 文件路径'
    $pattern=$inputBox.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    $pattern.SetValue($path)
    Start-Sleep -Milliseconds 450
    Invoke-Control '开始高级导出'
}
try {
    Start-Trial
    Set-ProfilePath $invalid
    Wait-ForControl '*无法使用输出配置*'
    if((Test-Path -LiteralPath $queue) -or (Test-Path -LiteralPath $out)) {throw 'Invalid input created a queue or output'}
    Write-Result 'PASS invalid profile stopped before queue creation.'
    Close-Trial
    Start-Trial
    Set-ProfilePath $profile
    Wait-ForControl '高级导出完成：1 张，失败 0 张*'
    Close-Trial
    if((Test-Path -LiteralPath $queue) -or !(Test-Path -LiteralPath $out)) {throw 'Incomplete custom profile export'}
    $baseline=Join-Path $work 'sRGB.tif'
    & $lab render $raw 0 $baseline (Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm')
    if($LASTEXITCODE) {throw 'Default render failed'}
    $result=& $lab verify-icc $baseline $profile $out
    if($LASTEXITCODE) {throw 'Custom RGB16 comparison failed'}
    Write-Result $result
    # Reopen the tagged TIFF. A no-edit export using the identical output
    # profile must preserve all input samples instead of round-tripping via sRGB.
    $outHash=(Get-FileHash -LiteralPath $out).Hash
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=reference --settings-dir "'+$settings+'" "'+$out+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl '*ICC → sRGB*'
    Set-ProfilePath $profile
    Wait-ForControl '高级导出完成：1 张，失败 0 张*'
    Close-Trial
    $roundtrip=Join-Path (Split-Path $out) 'NefKon Exports\测试_export_export.tif'
    & $lab compare $out $roundtrip
    if($LASTEXITCODE -or (Get-FileHash -LiteralPath $out).Hash -ne $outHash){throw 'Same-profile raster round trip differed'}
    Write-Result 'PASS managed TIFF preview and unchanged full-size, same-profile re-export.'
    if((Get-FileHash -LiteralPath $Source).Hash -ne $sourceHash -or
       (Get-FileHash -LiteralPath $raw).Hash -ne $sourceHash -or
       (Get-FileHash -LiteralPath $profile).Hash -ne $profileHash) {throw 'Source or ICC file changed'}
    Write-Result 'PASS full-size RGB16 export, profile and source hashes unchanged.'
} finally {
    Close-Trial
    Write-Output "Evidence: $work"
}
