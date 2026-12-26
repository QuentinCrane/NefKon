[CmdletBinding()]
param([Parameter(Mandatory)][string]$Source,
 [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-split-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
Write-Host "Evidence: $run"
$old='DSC_4345.NEF'
$new='只改原片.NEF'
$raw=Join-Path $run $old
$newPath=Join-Path $run $new
$folder=New-Item -ItemType Directory -Path (Join-Path $run 'NKSC_PARAM')
$edits=New-Item -ItemType Directory -Path (Join-Path $run 'NefKon Edits')
$photoFiles=@($old,'DSC_4345.JPG',"NKSC_PARAM\$old.nksc",'NKSC_PARAM\DSC_4345.JPG.nksc')
$before=@{}
foreach($path in $photoFiles){
 $original=Join-Path $Source $path
 $before[$path]=(Get-FileHash -LiteralPath $original).Hash
 Copy-Item -LiteralPath $original -Destination (Join-Path $run $path)
}
@('version = 2','[edits]','rating = 3','label = 1','ev = 0.25','saturation = 0.5') | Set-Content -LiteralPath "$edits\$old.toml" -Encoding ascii
$recipeHash=(Get-FileHash -LiteralPath "$edits\$old.toml").Hash
function Assert-Pair{
 foreach($path in $photoFiles){
    $original=Join-Path $Source $path
    $current=Join-Path $run $path.Replace($old,$new)
    if((Get-FileHash -LiteralPath $current).Hash -ne $before[$path] -or (Get-FileHash -LiteralPath $original).Hash -ne $before[$path]){throw "Changed $path"}
 }
 foreach($p in @((Join-Path $run $old),"$folder\$old.nksc","$edits\$old.toml","$edits\DSC_4345.JPG.toml")){
    if(Test-Path -LiteralPath $p){throw "Unexpected file: $p"}
 }
}
function Start-PairTest{
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*'
}
try{
 Start-PairTest
 Invoke-Control '独立保存，手动同步'
 Invoke-Control '显示(V)'
 $pair='将 RAW 和 JPEG 对显示为单个图像'
 $toggle=(Find-Control $pair).GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
 if($toggle.Current.ToggleState -ne 'On'){throw 'Expected grouped RAW/JPEG pair'}
 Invoke-Control $pair
 if(Find-Control $pair){Invoke-Control '显示(V)'}
 Invoke-Control '浏览器(B)'
 Invoke-Control '重命名照片 F2'
 Wait-ForControl '文件操作输入'
 $inputName=@(Get-Controls|Where-Object{$_.Current.Name -eq '文件操作输入' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit'})[0]
 $inputName.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($new)
 Start-Sleep -Milliseconds 300
 if((Find-Control '确认文件操作').Current.IsEnabled){throw 'Missing explicit sidecar consent'}
 Invoke-Control '同时重命名这张 NEF 的尼康旁文件'
 Invoke-Control '确认文件操作'
 Wait-ForControl '已重命名*只改原片.NEF'
 Assert-Pair
 if((Get-FileHash "$edits\$new.toml").Hash -ne $recipeHash){throw 'Independent recipe changed'}
 Write-Result 'PASS split RAW/JPEG, explicit confirmation, exact NEF, sidecar, recipe and JPEG pair.'
 $slider=Find-Control 'EV'
 $slider.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue(0.5)
 Start-Sleep -Milliseconds 1500
 Close-Trial
 Assert-Pair
 $saved=Get-Content "$edits\$new.toml" -Raw
 if($saved -notmatch '(?m)^ev = 0\.5\s*$' -or $saved -notmatch 'rating = 3' -or $saved -notmatch 'label = 1' -or $saved -notmatch 'saturation = 0.5'){throw 'Unexpected edits'}
 $raw=$newPath
 Start-PairTest
 $v=(Find-Control 'EV').GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).Current.Value
 if([math]::Abs($v-0.5) -gt 0.001){throw "Wrong reloaded EV: $v"}
 Close-Trial
 Assert-Pair
 Write-Result 'PASS restarted at +0.50 EV with JPEG, both sidecars, NEF, and all sources unchanged.'
}finally{Close-Trial}
