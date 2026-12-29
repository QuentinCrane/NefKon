[CmdletBinding()]
param([string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
 [string]$Source=(Join-Path $PSScriptRoot '..\..\samples'),[switch]$AllSamples)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$lab=Join-Path (Split-Path $exe) 'nefkon-lab.exe'
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-camera-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$folder=New-Item -ItemType Directory -Path (Join-Path $run 'NEF')
$original=Join-Path $Source 'DSC_4301.NEF'
$hash=(Get-FileHash -LiteralPath $original).Hash
$raw=Join-Path $folder 'DSC_4301.NEF'
Copy-Item -LiteralPath $original -Destination $raw
$recipe=Join-Path $folder 'NefKon Edits\DSC_4301.NEF.toml'
if($AllSamples){
 $photos=@(Get-ChildItem -LiteralPath $Source -File -Filter '*.NEF')
 if($photos.Count -ne 10){throw 'Expected ten original test files'}
 foreach($photo in $photos){
    $before=(Get-FileHash -LiteralPath $photo.FullName).Hash
    $measurement=& $lab estimate-camera $photo.FullName
    if($LASTEXITCODE -or $measurement -notmatch 'tone: true, geometry: (true|false).*matched: (\d+), held_out: (\d+), before: ([0-9.]+), after: ([0-9.]+)'){throw "Estimation failed for $photo"}
    if([double]$Matches[5] -ge [double]$Matches[4] -or [int]$Matches[3] -lt 1000){throw 'No reliable tone improvement'}
    if(($Matches[1] -eq 'true') -ne ($photo.Name -eq 'DSC_4301.NEF')){throw "Unexpected geometry on $photo"}
    if((Get-FileHash -LiteralPath $photo.FullName).Hash -ne $before){throw "Changed $photo"}
    Write-Result "PASS $($photo.Name) matches $($Matches[2]) patches $($Matches[3]) before $($Matches[4]) after $($Matches[5]) geometry $($Matches[1])"
 }
}
function Open-Measurement{
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*'
}
function Wait-ForFit([bool]$expected){
 $until=(Get-Date).AddSeconds(35)
 do{
    Start-Sleep -Milliseconds 200
    if($proc.HasExited){throw 'Application exited'}
    if(Test-Path -LiteralPath $recipe){
        $text=[IO.File]::ReadAllText($recipe)
        if(($text.Contains('[edits.camera_fit]')) -eq $expected){
            if($expected -and ($text -notmatch 'geometry = true' -or $text -notmatch 'tone = true' -or $text -notmatch 'corner_ev = 0\.[1-9]')){throw 'Missing Z30 corrections'}
            return
        }
    }
 }while((Get-Date) -lt $until)
 throw "Timed out waiting for calibrated recipe $expected"
}
function Wait-ForChroma([bool]$enabled){
 $value=$enabled.ToString().ToLowerInvariant()
 $until=(Get-Date).AddSeconds(15)
 do{
    if($proc.HasExited){throw 'Application exited'}
    $text=[IO.File]::ReadAllText($recipe)
    if($text -match "(?m)^\[edits\.camera_fit\.chroma\]\r?\nenabled = $value\r?\nsigma = [1-9]\d*\r?\nedge = 5568\r?$"){return}
    Start-Sleep -Milliseconds 200
 }while((Get-Date) -lt $until)
 throw "Could not confirm saved colour noise control $value"
}
function Wait-ForColorRefinement([bool]$enabled){
 $value=$enabled.ToString().ToLowerInvariant()
 $until=(Get-Date).AddSeconds(15)
 do{
    if($proc.HasExited){throw 'Application exited'}
    $text=[IO.File]::ReadAllText($recipe)
    if($text -match "(?m)^\[edits\.camera_fit\.color_refinement\]\r?\nenabled = $value\r?\ncoefficients = \["){return}
    Start-Sleep -Milliseconds 200
 }while((Get-Date) -lt $until)
 throw "Could not confirm colour refinement $value"
}
function Wait-ForVivid([bool]$enabled, [int]$style){
 $value=$enabled.ToString().ToLowerInvariant()
 $until=(Get-Date).AddSeconds(15)
 do{
    if($proc.HasExited){throw 'Application exited'}
    $text=[IO.File]::ReadAllText($recipe)
    if($text -match "(?m)^vivid_from_portrait = $value\r?$" -and $text -match "(?m)^style = $style\r?$"){return}
    Start-Sleep -Milliseconds 200
 }while((Get-Date) -lt $until)
 throw "Could not confirm saved vivid control $value with style $style"
}
try{
 Open-Measurement
 Invoke-Control '调整(A)'
 Invoke-Control '从内嵌预览估算机内观感'
 Wait-ForFit $true
 $saved=(Get-FileHash -LiteralPath $recipe).Hash
 Invoke-Control '编辑(E)'
 Invoke-Control '撤销调整*Ctrl+Z'
 Wait-ForFit $false
 Invoke-Control '编辑(E)'
 Invoke-Control '重做调整*Ctrl+Y'
 Wait-ForFit $true
 Close-Trial
 if((Get-FileHash $recipe).Hash -ne $saved){throw 'Redo changed the measurement'}
 Open-Measurement
 Wait-ForChroma $true
 if(!(Find-Control '抑制彩色噪点')){Invoke-Control '相机校正 / 镜头校正'}
 Wait-ForControl '抑制彩色噪点'
 Wait-ForColorRefinement $true
 Invoke-Control '精细颜色校正'
 Wait-ForColorRefinement $false
 Wait-ForChroma $true
 Invoke-Control '精细颜色校正'
 Wait-ForColorRefinement $true
 if((Get-FileHash -LiteralPath $recipe).Hash -ne $saved){throw 'Colour refinement toggle changed the recipe'}
 Write-Result 'PASS colour refinement restored exactly and did not disable noise reduction.'
 Invoke-Control '抑制彩色噪点'
 Wait-ForChroma $false
 Invoke-Control '抑制彩色噪点'
 Wait-ForChroma $true
 if((Get-FileHash $recipe).Hash -ne $saved){throw 'Toggling colour noise changed the estimate'}
 Write-Result 'PASS colour noise setting survives restart and can be toggled independently.'
 Wait-ForVivid $true 0
 Invoke-Control '鲜艳风格补偿低对比人像'
 Wait-ForVivid $false 0
 Invoke-Control '鲜艳风格补偿低对比人像'
 Wait-ForVivid $true 0
 if((Get-FileHash $recipe).Hash -ne $saved){throw 'Toggling vivid compensation changed the estimate'}
 Invoke-Control '选择照片风格'
 Invoke-Control '鲜艳'
 Wait-ForVivid $true 2
 Close-Trial
 Open-Measurement
 Wait-ForVivid $true 2
 Write-Result 'PASS low-contrast portrait compensation, vivid selection and restart.'
 Invoke-Control 'TIFF 16 位'
 Wait-ForControl '已导出 *.tif*'
 $out=Get-Item "$folder\NefKon Exports\*.tif"
 $profile=Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm'
 $cli=Join-Path $run 'cli.tif'
 & $lab render-recipe $raw $cli $profile|Out-Null
 if($LASTEXITCODE){throw 'Recipe export failed'}
 & $lab compare $cli $out.FullName
 if($LASTEXITCODE){throw 'GUI and CLI output differ'}
 Invoke-Control '调整(A)'
 Invoke-Control '移除当前照片的机内观感估算'
 Wait-ForFit $false
 Close-Trial
 if((Get-FileHash $raw).Hash -ne $hash -or (Get-FileHash $original).Hash -ne $hash){throw 'Source modified'}
 Write-Result 'PASS calibrated NEF alone, undo, redo, restart, equal RGB16 and ICC via GUI and CLI, removed fit. Source hashes unchanged.'
}finally{ Close-Trial;Write-Host "Evidence: $run" }
