#Requires -Version 7.2
[CmdletBinding()]
param(
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [string]$Source=(Join-Path $PSScriptRoot '..\..\samples'),
    [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-library-handoff')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$Source=(Resolve-Path -LiteralPath $Source).Path
$run=[IO.Directory]::CreateDirectory((Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))).FullName
$log=Join-Path $run 'results.txt'
$inputDir=[IO.Directory]::CreateDirectory((Join-Path $run 'source')).FullName
$seedDir=[IO.Directory]::CreateDirectory((Join-Path $run 'seeds')).FullName
$destination=Join-Path $run 'handoff'
$files=@('DSC_4301.NEF','DSC_4345.NEF','DSC_4301.JPG','DSC_4305.JPG')
$sourceHashes=@{}
foreach($name in $files){
    $sourcePath=Join-Path $Source $name
    $sourceHashes[$name]=(Get-FileHash -LiteralPath $sourcePath).Hash
    Copy-Item -LiteralPath $sourcePath -Destination $seedDir
}
$raw=Join-Path $seedDir 'DSC_4301.NEF'
$recipe=@'
version = 2
[edits]
rating = 4
label = 5
protected = true
ev = 0.75
'@
$version=$recipe.Replace('0.75','-0.5')
$localXmp=@'
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="4"/></rdf:RDF></x:xmpmeta>
'@
function Write-Record($path,$content){
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $path))
    [IO.File]::WriteAllText($path,$content,[Text.UTF8Encoding]::new($false))
}
$expected=@{}
$logicalBytes=0L
for($i=1; $i -le 100; $i++){
    if($i % 5 -eq 1){$seed=$files[0]}elseif($i % 5 -eq 2){$seed=$files[1]}elseif($i % 2 -eq 0){$seed=$files[2]}else{$seed=$files[3]}
    $logicalBytes+=(Get-Item -LiteralPath (Join-Path $seedDir $seed)).Length
}
if([IO.DriveInfo]::new([IO.Path]::GetPathRoot($run)).AvailableFreeSpace -lt (2*$logicalBytes+512MB)){
    throw "Not enough free space for isolated fixture and target: $run"
}
for($i=1; $i -le 100; $i++){
    if($i % 5 -eq 1){$seed=$files[0]}elseif($i % 5 -eq 2){$seed=$files[1]}elseif($i % 2 -eq 0){$seed=$files[2]}else{$seed=$files[3]}
    $folder=if($i -le 50){'批次A'}else{'批次B\嵌套'}
    $parent=[IO.Directory]::CreateDirectory((Join-Path $inputDir $folder)).FullName
    $leaf='照片-{0:D3}{1}' -f $i,[IO.Path]::GetExtension($seed)
    $photo=Join-Path $parent $leaf
    try{[void](New-Item -ItemType HardLink -Path $photo -Target (Join-Path $seedDir $seed))}
    catch{Copy-Item -LiteralPath (Join-Path $seedDir $seed) -Destination $photo}
    if($i % 5 -ne 0){
        Write-Record (Join-Path $parent "NefKon Edits\$leaf.toml") $recipe
        Write-Record (Join-Path $parent "NefKon Versions\$leaf\底稿.toml") $version
        Write-Record (Join-Path $parent "NefKon Metadata\$leaf.xmp") $localXmp
    }
}
Get-ChildItem -LiteralPath $inputDir -File -Recurse | ForEach-Object{
    $relative=[IO.Path]::GetRelativePath($inputDir,$_.FullName)
    $expected[$relative]=(Get-FileHash -LiteralPath $_.FullName).Hash
}
if($expected.Count -ne 340){throw "Expected 100 photos and 240 records, got $($expected.Count)"}
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$settings=Join-Path $run 'settings'
function Wait-Result($name){
    $deadline=(Get-Date).AddMinutes(5)
    while((Get-Date) -lt $deadline){
        if($proc.HasExited){throw "App exited before $name"}
        if(Find-Control $name){return}
        Start-Sleep -Milliseconds 250
    }
    throw "Missing completion: $name"
}
function Import-ThroughMenu($from,$to,$preserve){
    Invoke-Control '文件(F)'
    Wait-ForControl '传输照片(T)*'
    Invoke-Control '传输照片(T)*'
    Wait-ForControl '导入来源目录'
    (Find-Control '导入来源目录').GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($from)
    Start-Sleep -Milliseconds 350
    (Find-Control '导入目标目录').GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($to)
    Start-Sleep -Milliseconds 350
    $mode='保留 NefKon 编辑记录与版本'
    $toggle=(Find-Control $mode).GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
    if($toggle.Current.ToggleState -ne [Windows.Automation.ToggleState]::Off){throw 'Import must default to original-only'}
    if($preserve){
        Invoke-Control $mode
        if((Find-Control $mode).GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Current.ToggleState -ne [Windows.Automation.ToggleState]::On){throw 'Library handoff was not selected'}
    }
    Invoke-Control '开始复制导入'
}
function Assert-Transfer{
    foreach($relative in $expected.Keys){
        $a=Join-Path $inputDir $relative
        $b=Join-Path $destination $relative
        if((Get-FileHash -LiteralPath $a).Hash -ne $expected[$relative]){throw "Modified source: $relative"}
        if((Get-FileHash -LiteralPath $b).Hash -ne $expected[$relative]){throw "Destination mismatch: $relative"}
    }
    $actual=@(Get-ChildItem -LiteralPath $destination -File -Recurse | Where-Object {$_.Name -notlike '*.lock'})
    if($actual.Count -ne $expected.Count){throw "Unexpected destination files: $($actual.Count)"}
}
try{
    Start-Trial
    Import-ThroughMenu $inputDir $destination $true
    Wait-Result '无损交接完成：复制 100，跳过重名 0，错误 0'
    Assert-Transfer
    Write-Result 'PASS: GUI handoff copied 100 real NEF/JPEG files and 240 exact independent records; source unchanged.'
    Close-Trial
    Start-Trial
    Import-ThroughMenu $inputDir $destination $true
    Wait-Result '无损交接完成：复制 0，跳过重名 100，错误 0'
    Assert-Transfer
    Write-Result 'PASS: real GUI retry skipped 100 already imported photos and changed nothing.'
    Close-Trial
    $defaultSource=[IO.Directory]::CreateDirectory((Join-Path $run 'default-source')).FullName
    $defaultDestination=Join-Path $run 'default-target'
    Copy-Item -LiteralPath (Join-Path $seedDir 'DSC_4301.JPG') -Destination $defaultSource
    Write-Record (Join-Path $defaultSource 'NefKon Edits\DSC_4301.JPG.toml') $recipe
    Start-Trial
    Import-ThroughMenu $defaultSource $defaultDestination $false
    Wait-Result '导入完成：复制 1，跳过重名 0，错误 0，套用调整 0 张，写入独立 XMP 0 份'
    if(Test-Path -LiteralPath (Join-Path $defaultDestination 'NefKon Edits')){throw 'Default original import copied recipe'}
    Write-Result 'PASS: normal import still copies original only by default.'
    Close-Trial
    $settings=Join-Path $run 'handoff-reopen-settings'
    $raw=Join-Path $destination '批次A\照片-001.NEF'
    Start-Trial
    Wait-ForControl 'RAW 显影*'
    Close-Trial
    Assert-Transfer
    foreach($name in $files){
        if((Get-FileHash -LiteralPath (Join-Path $Source $name)).Hash -ne $sourceHashes[$name]){throw "Original sample changed: $name"}
    }
    Write-Result 'PASS: reopened copied real RAW in separate settings; all original/source/destination SHA-256 fingerprints unchanged.'
}finally{
    Close-Trial
    Write-Host "Evidence directory (isolated; retained for review): $run"
}
