# Validate actual accessible labels and bounds on the preview, not parsed EXIF alone.
[CmdletBinding()]
param(
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [string]$Source=(Join-Path $PSScriptRoot '..\..\samples'),
    [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-shooting')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$photos=New-Item -ItemType Directory -Path (Join-Path $run '试拍')
$hash=@{}
foreach($name in 'DSC_4301.NEF','DSC_4345.NEF'){
    $file=Join-Path $Source $name
    $hash[$name]=(Get-FileHash -LiteralPath $file).Hash
    Copy-Item -LiteralPath $file -Destination $photos
}
$raw=Join-Path $photos 'DSC_4345.NEF'
$edits=New-Item -ItemType Directory -Path (Join-Path $photos 'NefKon Edits')
$recipe=Join-Path $edits 'DSC_4345.NEF.toml'
"version = 1`n[edits]`nev = 1.75`nwb_kelvin = 3000" | Set-Content -LiteralPath $recipe -Encoding ascii
$recipeHash=(Get-FileHash -LiteralPath $recipe).Hash
$expected=@('2026/12/17 16:41:43.34','Nikon Z 30','L(5568x3712), DX - 23.0 MB','35mm - ISO 400','1/500秒(自动)  - f/0','0EV - Auto1, 0, 0 (4240K)')
function Assert-Card {
    Wait-ForControl $expected[-1]
    $elements=Get-Controls
    $window=[NefKonTrialWindow]::Find($proc)
    if($window -eq [IntPtr]::Zero){throw 'Missing workspace window'}
    $bounds=[Windows.Automation.AutomationElement]::FromHandle($window).Current.BoundingRectangle
    $bottom=0
    foreach($line in $expected){
        $item=@($elements | Where-Object {$_.Current.Name -ceq $line})
        if($item.Count -ne 1){throw "Expected one card row '$line', got $($item.Count)"}
        $r=$item[0].Current.BoundingRectangle
        if(!$bounds.Contains($r) -or $r.IsEmpty -or $r.Top -lt $bottom){throw "Clipped or overlapping '$line' at $r within $bounds after $bottom"}
        $bottom=$r.Bottom
    }
    if((Get-FileHash -LiteralPath $recipe).Hash -ne $recipeHash){throw 'Photo edit modified on read'}
}
try {
    foreach($style in 'reference','classic','studio'){
        $proc=Start-Process -FilePath $exe -ArgumentList ('--ui='+$style+' --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
        Wait-ForControl 'RAW 显影*+1.75 EV*'
        if($style -eq 'studio'){
            if(Find-Control $expected[-1]){throw 'Studio should start with the shooting overlay hidden'}
            Invoke-Control '拍摄信息'
        }
        Assert-Card
        Write-Result "PASS $style 6 shooting rows in order. Source EV 0 and Auto1 4240K despite +1.75 and WB 3000K."
        if($style -eq 'reference'){
            Invoke-Control '拍摄信息'
            if(Find-Control $expected[-1]){throw 'Card still visible after toggle'}
            Invoke-Control '拍摄信息'
            Assert-Card
            Invoke-Control '100% 原尺寸'
            Wait-ForControl '缩放倍率 100%'
            Assert-Card
            Invoke-Control '适合窗口'
            Invoke-Control '照片 DSC_4301.NEF'
            Wait-ForControl '*Auto1, 0, 0 (5100K)'
            if(Find-Control $expected[-1]){throw 'Stale 4240K'}
            Invoke-Control '两张图像'
            Wait-ForControl '*Auto1, 0, 0 (4240K)'
            Wait-ForControl '*Auto1, 0, 0 (5100K)'
            Write-Result 'PASS toggle, native, fit, photo change and two independent cards at 5100K and 4240K.'
        }
        Close-Trial
    }
    foreach($name in $hash.Keys){
        foreach($folder in $Source,$photos){
            if((Get-FileHash -LiteralPath (Join-Path $folder $name)).Hash -ne $hash[$name]){throw "Photo changed: $name"}
        }
    }
    if((Get-FileHash $recipe).Hash -ne $recipeHash){throw 'Recipe changed'}
    Write-Result 'PASS originals, copies and recipe hashes unchanged.'
} finally { Close-Trial; Write-Host "Evidence: $run" }
