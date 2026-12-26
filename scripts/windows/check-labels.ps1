[CmdletBinding()]
param(
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [string]$Source=(Join-Path $PSScriptRoot '..\..\samples'),
    [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-labels'),
    [switch]$CompoundOnly
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$photos=New-Item -ItemType Directory -Path (Join-Path $run '标签回归')
$edits=New-Item -ItemType Directory -Path (Join-Path $photos 'NefKon Edits')
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$hash=@{}
$names=@('DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF')
foreach($file in $names) {
    $hash[$file]=(Get-FileHash -LiteralPath (Join-Path $Source $file)).Hash
    Copy-Item -LiteralPath (Join-Path $Source $file) -Destination $photos
}
$raw=Join-Path $photos $names[0]
function Get-RecordPath($index){ Join-Path $edits ($names[$index]+'.toml') }
function Assert-Fields([int]$index,[int]$label,[int]$rating){
    $path=Get-RecordPath $index
    $deadline=(Get-Date).AddSeconds(10)
    while((Get-Date) -lt $deadline){
        if(Test-Path -LiteralPath $path){
            $v=Get-Content -LiteralPath $path
            if($v -contains 'version = 2' -and $v -contains "label = $label" -and $v -contains "rating = $rating"){
                if($v -match '^red = '){throw 'legacy field was re-serialized'}
                return
            }
        }
        Start-Sleep -Milliseconds 200
    }
    throw "Expected label $label rating $rating for $path"
}
function Assert-Photos {
    foreach($file in $names){
        foreach($folder in $Source,$photos){
            if((Get-FileHash -LiteralPath (Join-Path $folder $file)).Hash -ne $hash[$file]){
                throw "Photo modified $file"
            }
        }
    }
}
function Select-AllPhotos {Invoke-Control '编辑(E)';Invoke-Control '全选 Ctrl+A'}
function Test-Compound {
    function Open-Compound { Invoke-Control '编辑(E)'; Invoke-Control '组合选择照片…'; Wait-ForControl '选择匹配照片' }
    Open-Compound
    if ((Find-Control '选择匹配照片').Current.IsEnabled) { throw 'Empty criteria must not replace selection' }
    Invoke-Control '四星'; Invoke-Control '三星'; Invoke-Control '橙色'; Invoke-Control '蓝色'
    Wait-ForControl '匹配 1 / 4 张'
    Invoke-Control '选择匹配照片'
    Assert-Gallery 4 $names
    Set-PhotoLabel 5
    Assert-Fields 3 5 3
    Assert-Fields 0 2 -1; Assert-Fields 1 9 4; Assert-Fields 2 7 0
    Open-Compound
    Invoke-Control '橙色'; Invoke-Control '粉红色'
    Wait-ForControl '匹配 2 / 4 张'
    Invoke-Control '取消选择条件'
    Set-PhotoLabel 6
    Assert-Fields 3 6 3
    Assert-Fields 0 2 -1; Assert-Fields 1 9 4
    Open-Compound
    Invoke-Control '橙色'; Invoke-Control '粉红色'; Invoke-Control '选择匹配照片'
    Invoke-Control '2★'
    Assert-Fields 0 2 2; Assert-Fields 1 9 2
    Assert-Fields 2 7 0; Assert-Fields 3 6 3
    Write-Result 'PASS compound preview/selection, shared OR/AND matcher, cancellation preserved selection, batch changed exactly two photos.'
}
$legacy=Get-RecordPath 0
@('version = 1','[edits]','red = true','rating = 2','ev = 0.75')|Set-Content -LiteralPath $legacy -Encoding ascii
$old=(Get-FileHash $legacy).Hash
try{
    if($CompoundOnly) {
        $labels=@(2,9,7,6); $ratings=@(-1,4,0,3)
        foreach($i in 0..3) {
            @('version = 2','[edits]',"rating = $($ratings[$i])","label = $($labels[$i])")|Set-Content -LiteralPath (Get-RecordPath $i) -Encoding ascii
        }
        Start-Trial; Test-Compound; Close-Trial; Assert-Photos; return
    }
    Start-Trial
    Invoke-Control '筛选与排序'
    Invoke-Control '筛选标签 1 红色'
    Assert-Gallery 1 @($names[0])
    Invoke-Control '关闭筛选栏'
    Assert-Gallery 4 $names
    if((Get-FileHash $legacy).Hash -ne $old){throw 'Viewing changed legacy recipe'}
    Invoke-Control '2★'
    Assert-Fields 0 1 0
    foreach($i in (2..9)+@(0,1)){
        Set-PhotoLabel $i
        Assert-Fields 0 $i 0
    }
    if((Get-Content $legacy) -notcontains 'ev = 0.75'){throw 'Legacy EV lost'}
    Invoke-Control '标记待删除'
    Assert-Fields 0 1 -1
    Assert-Photos
    Invoke-Control '标记待删除'
    Assert-Fields 0 1 0
    Write-Result 'PASS no change on legacy read, all labels 0..9, rating toggle and safe reject toggle, EV retained.'
    Select-AllPhotos
    Set-PhotoLabel 6
    Invoke-Control '3★'
    foreach($i in 0..3){Assert-Fields $i 6 3}
    Invoke-Control '照片 DSC_4301.NEF'
    Invoke-Control '两张图像'
    Select-AllPhotos
    Set-PhotoLabel 2
    Invoke-Control '1★'
    Assert-Fields 0 2 1
    foreach($i in 1..3){Assert-Fields $i 6 3}
    Invoke-Control '四张图像'
    Select-AllPhotos
    Invoke-Control '标记待删除'
    Assert-Fields 0 2 -1
    foreach($i in 1..3){Assert-Fields $i 6 3}
    Invoke-Control '图像查看器'
    Invoke-Control '照片 DSC_4333.NEF'
    Invoke-Control 'DSC_4333.NEF 4★'
    Set-PhotoLabel 9 'DSC_4333.NEF 选择颜色标签'
    Assert-Fields 1 9 4
    Invoke-Control '切换照片保护'
    Invoke-Control '照片 DSC_4335.NEF'
    Invoke-Control 'XMP/IPTC'
    Set-PhotoLabel 0 '面板选择颜色标签'
    Invoke-Control '面板3★'
    Assert-Fields 2 0 0
    Write-Result 'PASS multi-selection, active image only in 2/4, thumbnail commands, inspector labels and star cancellation.'
    Close-Trial
    Start-Trial
    Invoke-Control '筛选与排序'
    Invoke-Control '筛选待删除'
    Assert-Gallery 1 @($names[0])
    Invoke-Control '筛选四星'
    Assert-Gallery 2 @($names[0],$names[1])
    Invoke-Control '筛选标签 9 粉红色'
    Assert-Gallery 1 @($names[1])
    Invoke-Control '筛选标签 2 橙色'
    Assert-Gallery 2 @($names[0],$names[1])
    Invoke-Control '筛选已保护'
    Assert-Gallery 1 @($names[1])
    Invoke-Control '切换照片保护'
    Assert-Gallery 0 @()
    Invoke-Control '清除筛选'
    Assert-Gallery 4 $names
    Invoke-Control '筛选未评级'
    Invoke-Control '筛选标签 0 无标签'
    Assert-Gallery 1 @($names[2])
    Set-PhotoLabel 7
    Assert-Gallery 0 @()
    Invoke-Control '关闭筛选栏'
    Assert-Gallery 4 $names
    Assert-Fields 0 2 -1
    Assert-Fields 1 9 4
    Assert-Fields 2 7 0
    Assert-Fields 3 6 3
    Test-Compound
    Close-Trial
    Assert-Photos
    Write-Result 'PASS restart, OR within rating and label, AND across groups, protection, no-results edits, unlabelled and unrated. All hashes unchanged.'
}finally{Close-Trial; Write-Host "Evidence: $run"}
