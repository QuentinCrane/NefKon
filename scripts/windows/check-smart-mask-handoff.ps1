#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ExePath,
    [Parameter(Mandatory)][string]$PhotoPath,
    [Parameter(Mandatory)][string]$EvidencePath
)
# Actual UIA import, scoped to a newly launched instance and new settings.
# Inputs must be an isolated, saved RAW AI-mask fixture. Only copies are opened.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$photo=(Resolve-Path -LiteralPath $PhotoPath).Path
if($photo -notmatch '(?i)\.(nef|nrw|dng|arw|cr2|cr3|raf|rw2)$'){throw 'Supply an isolated RAW fixture.'}
$leaf=[IO.Path]::GetFileName($photo)
$parent=[IO.Path]::GetDirectoryName($photo)
$run=[IO.Directory]::CreateDirectory((Join-Path $EvidencePath ('smart-mask-handoff-'+[guid]::NewGuid().ToString('N')))).FullName
$inputDir=[IO.Directory]::CreateDirectory((Join-Path $run 'isolated-source')).FullName
$destination=Join-Path $run 'handoff'
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$report=Join-Path $run 'result.json'
$raw=Join-Path $inputDir $leaf
function Assert-Regular($path,[bool]$dir=$false){
    $item=Get-Item -LiteralPath $path -Force
    if(($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or $item.PSIsContainer -ne $dir){
        throw "Unexpected link or file type: $path"
    }
    $item
}
function Get-Family($photoPath){
    $name=[IO.Path]::GetFileName($photoPath)
    $base=[IO.Path]::GetDirectoryName($photoPath)
    [void](Assert-Regular $base $true)
    $out=@{}
    $out[$name]=(Assert-Regular $photoPath).FullName
    foreach($record in @(
        @{Folder='NefKon Edits';Suffix='.toml'; Nested=$false},
        @{Folder='NefKon Metadata';Suffix='.xmp';Nested=$false},
        @{Folder='NefKon Versions';Suffix='';Nested=$true},
        @{Folder='NefKon Masks';Suffix='';Nested=$true}
    )){
        $root=Join-Path $base $record.Folder
        if(!(Test-Path -LiteralPath $root)){continue}
        [void](Assert-Regular $root $true)
        $member=Join-Path $root ($name+$record.Suffix)
        if(!(Test-Path -LiteralPath $member)){continue}
        if(!$record.Nested){
            $out[(Join-Path $record.Folder ($name+$record.Suffix))]=(Assert-Regular $member).FullName
            continue
        }
        [void](Assert-Regular $member $true)
        foreach($item in Get-ChildItem -LiteralPath $member -Force){
            if($item.Name.EndsWith('.lock',[StringComparison]::OrdinalIgnoreCase)){continue}
            [void](Assert-Regular $item.FullName)
            $out[(Join-Path (Join-Path $record.Folder $name) $item.Name)]=$item.FullName
        }
    }
    return $out
}
function Get-Sha($files){
    $hashes=@{}
    foreach($relative in $files.Keys){$hashes[$relative]=(Get-FileHash -LiteralPath $files[$relative] -Algorithm SHA256).Hash}
    return $hashes
}
function Assert-Fingerprints($rootPhoto,$hashes){
    $actual=Get-Sha (Get-Family $rootPhoto)
    if($actual.Count -ne $hashes.Count){throw "Unexpected file count in $rootPhoto"}
    foreach($relative in $hashes.Keys){
        if(!$actual.ContainsKey($relative) -or $actual[$relative] -ne $hashes[$relative]){
            throw "Family SHA-256 mismatch in ${rootPhoto}: $relative"
        }
    }
}
$original=Get-Family $photo
$expected=Get-Sha $original
$recipe=Join-Path 'NefKon Edits' ($leaf+'.toml')
if(!$original.ContainsKey($recipe)){throw 'Missing saved independent recipe'}
$maskKeys=@($original.Keys | Where-Object {$_ -like ('NefKon Masks\'+$leaf+'\*.nkmask')})
if($maskKeys.Count -lt 1){throw 'No saved AI .nkmask files; save an AI mask on the isolated photo first.'}
foreach($relative in $maskKeys){
    $name=[IO.Path]::GetFileNameWithoutExtension($relative)
    if($name -notmatch '^[0-9a-f]{64}$' -or $expected[$relative] -ne $name){throw "Invalid mask content SHA: $relative"}
}
foreach($relative in $original.Keys){
    $target=Join-Path $inputDir $relative
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))
    Copy-Item -LiteralPath $original[$relative] -Destination $target
}
Assert-Fingerprints $raw $expected
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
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
    Wait-ForControl '传输照片*'
    Invoke-Control '传输照片*'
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

$result=[ordered]@{
    status='FAIL'
    evidence=$run
    source_photo=$photo
    isolated_source_photo=$raw
    handoff_photo=(Join-Path $destination $leaf)
    expected_sha256=$expected
    mask_count=$maskKeys.Count
    process_id=$null
}
try{
    Start-Trial
    $result.process_id=$proc.Id
    Import-ThroughMenu $inputDir $destination $true
    Wait-Result '无损交接完成：复制 1，跳过重名 0，错误 0'
    Assert-Fingerprints (Join-Path $destination $leaf) $expected
    $actual=@(Get-ChildItem -LiteralPath $destination -File -Recurse | Where-Object {$_.Name -notlike '*.lock'})
    if($actual.Count -ne $expected.Count){throw "Unexpected destination record count $($actual.Count)"}
    Assert-Fingerprints $raw $expected
    Assert-Fingerprints $photo $expected
    Close-Trial
    $result.status='PASS'
    Write-Result "PASS: actual app UIA handoff copied one RAW and all $($expected.Count-1) records ($($maskKeys.Count) mask assets), every SHA-256 equal."
    Write-Result "HANDOFF_PHOTO=$($result.handoff_photo)"
}catch{
    $result.error=$_.Exception.Message
    throw
}finally{
    try{
        Close-Trial
        Assert-Fingerprints $photo $expected
        $result.source_unchanged=$true
    }catch{
        $result.status='FAIL'
        $result.error=$_.Exception.Message
        throw
    }finally{
        $result | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $report -Encoding utf8
        Write-Host "Evidence retained: $run"
        Write-Host "Report: $report"
    }
}
