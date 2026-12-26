[CmdletBinding()]
param([Parameter(Mandatory)][string]$Source,
 [Parameter(Mandatory)][string]$ReferenceDirectory,
 [string]$CombinedDirectory,
 [string]$ReturnedSidecar,
 [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$lab=Join-Path (Split-Path $exe) 'nefkon-lab.exe'
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-selection-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
Write-Host "Evidence: $run"
function Initialize-SelectionTest($name,$original,$ev){
 $dir=New-Item -ItemType Directory -Path (Join-Path $run $name)
 $script:raw=Join-Path $dir $name
 $script:record=Join-Path (New-Item -ItemType Directory (Join-Path $dir 'NKSC_PARAM')) "$name.nksc"
 $script:recipe=Join-Path (New-Item -ItemType Directory (Join-Path $dir 'NefKon Edits')) "$name.toml"
 Copy-Item -LiteralPath (Join-Path $Source $name) -Destination $raw
 Copy-Item -LiteralPath $original -Destination $record
 $script:nef=(Get-FileHash $raw).Hash
 @('version = 2','[edits]','rating = 5','label = 9',('ev = '+$ev),'saturation = 0.5') | Set-Content -LiteralPath $recipe -Encoding ascii
}
function Open-SelectionTest {
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*'
}
function Open-SelectionReview {
 Invoke-Control '编辑(E)'
 Invoke-Control '核对尼康旁文件…'
}
function Send-Selection($scope){
 Invoke-Control "确认关联当前照片 · $scope"
 Invoke-Control '备份并写入尼康旁文件'
 Wait-ForControl '已写入尼康旁文件*'
}
function Assert-Local($stars,$label,$ev){
 $text=Get-Content -LiteralPath $recipe -Raw
 foreach($line in @("rating = $stars","label = $label","ev = $ev",'saturation = 0.5')){
    if($text -notmatch ("(?m)^"+[regex]::Escape($line)+"\s*$")){throw "Missing $line in $recipe"}
 }
 if((Get-FileHash $raw).Hash -ne $nef){throw 'NEF modified'}
}
function Assert-Remote($ref){
 if((Get-FileHash $record).Hash -ne (Get-FileHash -LiteralPath $ref).Hash){throw "Unexpected sidecar, wanted $ref"}
}
try{
 $name='DSC_4345.NEF'
 Initialize-SelectionTest $name "$ReferenceDirectory\initial.nksc" '0.25'
 $cases=@(foreach($i in 0..9){[pscustomobject]@{label=$i;rating=[Math]::Min($i,5);slug="label-$i"}})
 $cases+=@([pscustomobject]@{label=0;rating=5;slug='only5'},[pscustomobject]@{label=8;rating=0;slug='only8'})
 foreach($case in $cases){
    $folder=Join-Path $run $case.slug
    & $lab exchange-marks $raw $case.rating $case.label $folder | Out-Null
    if($LASTEXITCODE){throw "Could not generate $($case.slug)"}
    $actual=(Get-FileHash -LiteralPath "$folder\NKSC_PARAM\$name.nksc").Hash
    $expected=(Get-FileHash -LiteralPath "$ReferenceDirectory\$($case.slug).nksc").Hash
    if($actual -ne $expected){throw "Mismatch $($case.slug)"}
    $copy=Join-Path $folder $name
    if((Get-FileHash $copy).Hash -ne $nef){throw 'Source copy mismatch'}
    Remove-Item -LiteralPath $copy
 }
 Write-Result 'PASS 12 complete NX Studio sidecars matched byte for byte.'
 Open-SelectionTest
 Invoke-Control '自动同步已关联的 NEF'
 Open-SelectionReview
 Send-Selection '仅评级和标签'
 Assert-Remote "$ReferenceDirectory\label-9.nksc"
 Close-Trial
 if($ReturnedSidecar){
    Copy-Item -LiteralPath $ReturnedSidecar -Destination $record -Force
    Open-SelectionTest
    Assert-Local 2 9 '0.25'
    Assert-Remote $ReturnedSidecar
    Close-Trial
    Write-Result 'PASS real NX Studio return, two stars and pink, local exposure and saturation kept.'
 }
 Copy-Item -LiteralPath "$ReferenceDirectory\label-0.nksc" -Destination $record -Force
 Open-SelectionTest
 Assert-Local 0 0 '0.25'
 Set-PhotoLabel 8 '面板选择颜色标签'
 Start-Sleep -Milliseconds 1100
 Assert-Remote "$ReferenceDirectory\only8.nksc"
 Invoke-Control '面板5★'
 Start-Sleep -Milliseconds 1100
 Assert-Local 5 8 '0.25'
 Assert-Remote "$ReferenceDirectory\label-8.nksc"
 Close-Trial
 Write-Result 'PASS clear both on open and write label then stars via inspector.'
 $local=[IO.File]::ReadAllText($recipe).Replace('rating = 5','rating = 3')
 [IO.File]::WriteAllText($recipe,$local)
 Copy-Item -LiteralPath "$ReferenceDirectory\label-1.nksc" -Destination $record -Force
 Open-SelectionTest
 Invoke-Control '知道了'
 Open-SelectionReview
 Wait-ForControl '同步冲突*'
 Invoke-Control '取消核对'
 Close-Trial
 Assert-Local 3 8 '0.25'
 Assert-Remote "$ReferenceDirectory\label-1.nksc"
 Write-Result 'PASS conflicting changes survived cancellation.'
 if($CombinedDirectory){
    Initialize-SelectionTest 'DSC_4301.NEF' "$CombinedDirectory\red.nksc" '0.5'
    Open-SelectionTest
    Open-SelectionReview
    Invoke-Control '曝光、评级和标签'
    Send-Selection '曝光、评级和标签'
    $expected=[IO.File]::ReadAllText("$CombinedDirectory\pink.nksc").Replace('&lt;Gain&gt;1&lt;','&lt;Gain&gt;0.50&lt;')
    if([IO.File]::ReadAllText($record) -cne $expected){throw 'Combined write mismatch'}
    Close-Trial
    Copy-Item -LiteralPath "$CombinedDirectory\one.nksc" -Destination $record -Force
    Open-SelectionTest
    Assert-Local 1 9 '1.0'
    Invoke-Control '面板5★'
    Start-Sleep -Milliseconds 1100
    Assert-Remote "$CombinedDirectory\pink.nksc"
    Assert-Local 5 9 '1.0'
    Close-Trial
    Write-Result 'PASS combined write, automatic import and star-only update with exact original Gain.'
 }
}finally{Close-Trial}
