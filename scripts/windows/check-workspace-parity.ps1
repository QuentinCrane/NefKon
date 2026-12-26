# Run against a local Windows desktop at 100% display scaling.
[CmdletBinding()]
param(
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [string]$Source=(Join-Path $PSScriptRoot '..\..\samples'),
    [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-workspace')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$log=Join-Path $run 'results.txt'
$settings=Join-Path $run 'settings'
$empty=New-Item -ItemType Directory -Path (Join-Path $run '图库')
$dir=New-Item -ItemType Directory -Path (Join-Path $empty '样片')
$raw=Join-Path $dir 'DSC_4345.NEF'
$hashes=@{}
foreach($file in 'DSC_4345.NEF','DSC_4356.NEF','DSC_4365.NEF'){
    $original=Join-Path $Source $file
    $hashes[$file]=(Get-FileHash -LiteralPath $original).Hash
    Copy-Item -LiteralPath $original -Destination $dir
}
function Start-Capture($target,$shot){
    $argsList='--ui=reference --view=single --zoom-percent=10.5 --capture-size=2048x1097 --settings-dir "'+$settings+'" --capture-ui "'+$shot+'" "'+$target+'"'
    $script:proc=Start-Process -FilePath $exe -ArgumentList $argsList -WindowStyle Hidden -PassThru
    $deadline=(Get-Date).AddSeconds(35)
    while(!(Test-Path -LiteralPath $shot)){
        if($proc.HasExited -or (Get-Date) -gt $deadline){throw "Capture failed: $shot"}
        Start-Sleep -Milliseconds 200
    }
}
function Assert-PhotoControls([bool]$enabled){
    foreach($control in '启用当前调整','灰点','放大','100% 原尺寸'){
        Wait-ForControl $control
        if((Find-Control $control).Current.IsEnabled -ne $enabled){throw "Expected enabled=$enabled for $control"}
    }
}
try{
    Start-Capture $empty (Join-Path $run 'empty.png')
    Wait-ForControl '胶片文件夹 样片'
    Assert-PhotoControls $false
    Wait-ForControl 'EV 增加'
    if((Find-Control 'EV 增加').Current.IsEnabled){throw 'Exposure control enabled in empty folder'}
    Invoke-Control '胶片文件夹 样片'
    Wait-ForControl 'RAW 显影*'
    Assert-PhotoControls $true
    Assert-Gallery 3 $hashes.Keys
    Invoke-Control '筛选与排序'
    Wait-ForControl '筛选五星'
    Invoke-Control '筛选五星'
    Wait-ForControl '清除筛选并显示全部'
    Assert-PhotoControls $false
    if(Find-Control '胶片文件夹 *'){throw 'Filter results must not show folder tiles'}
    Invoke-Control '清除筛选并显示全部'
    Wait-ForControl 'RAW 显影*'
    Assert-PhotoControls $true
    Assert-Gallery 3 $hashes.Keys
    Close-Trial
    Write-Result 'PASS: empty folder, filmstrip navigation, zero matches, clear and restore with controls enabled.'
    $candidate=Join-Path $run 'single.png'
    Start-Capture $raw $candidate
    Close-Trial
    $measurements=@(& (Join-Path $PSScriptRoot 'measure-workspace.ps1') -RecordedBaseline -Candidate $candidate)
    $measurements | Export-Csv (Join-Path $run 'landmarks.csv')
    $measurements | Format-Table
    if($measurements.Count -ne 13 -or @($measurements | Where-Object Delta -ne 0).Count){
        throw 'Reference workspace differs from the recorded coordinates'
    }
    foreach($file in $hashes.Keys){
        if((Get-FileHash -LiteralPath (Join-Path $dir $file)).Hash -ne $hashes[$file]){throw "Modified: $file"}
    }
    foreach($folder in $empty,$dir){
        if(Test-Path -LiteralPath (Join-Path $folder 'NefKon Edits')){throw 'Unexpected edits during navigation'}
    }
    Write-Result 'PASS: 13 recorded landmarks, unchanged RAW copies, no edits.'
}finally{
    Close-Trial
    Write-Host "Evidence: $run"
}
