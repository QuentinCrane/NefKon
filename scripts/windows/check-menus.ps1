[CmdletBinding()]
param(
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [string]$Source=(Join-Path $PSScriptRoot '..\..\samples'),
    [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-menu')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$dir=New-Item -ItemType Directory -Path (Join-Path $run '样片')
$subdir=New-Item -ItemType Directory -Path (Join-Path $dir '二级图库')
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$hash=@{}
foreach($n in 'DSC_4301.NEF','DSC_4345.NEF','DSC_4301.JPG','DSC_4305.JPG'){
    $file=Join-Path $Source $n
    $folder=if($n.EndsWith('.JPG')){$subdir}else{$dir}
    $hash[$n]=(Get-FileHash -LiteralPath $file).Hash
    Copy-Item -LiteralPath $file -Destination $folder
}
$raw=Join-Path $dir 'DSC_4345.NEF'
$left=Join-Path $dir 'DSC_4301.NEF'
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
function Assert-Disabled($name){
    $el=Find-Control $name
    if(!$el -or $el.Current.IsEnabled){throw "Expected disabled item: $name"}
}
function Invoke-Menu($top,$item,$sub=''){
    if($top -ne '窗口(W)' -or !(Find-Control '工具栏显示')){Invoke-Control $top}
    if($sub){Invoke-Control "$item ⏵"}else{Invoke-Control $item}
    if($sub){Invoke-Control $sub}
}
function Assert-Record($file,$match){
    $record=Join-Path (Split-Path $file) ('NefKon Edits\'+(Split-Path $file -Leaf)+'.toml')
    $deadline=(Get-Date).AddSeconds(8)
    while((Get-Date) -lt $deadline){
        if((Test-Path -LiteralPath $record) -and (Get-Content -LiteralPath $record -Raw).Contains($match)){return}
        Start-Sleep -Milliseconds 200
    }
    throw "Expected $match in $record"
}
try{
    Start-Trial
    Invoke-Control '编辑(E)'
    Assert-Disabled '撤销调整*'
    Assert-Disabled '重做调整*'
    Invoke-Control '取消所有选择'
    Invoke-Control '文件(F)'
    Assert-Disabled '重命名照片 F2'
    Assert-Disabled '打印    Ctrl+P'
    Invoke-Control '文件(F)'
    Invoke-Menu '编辑(E)' '全选 Ctrl+A'
    Invoke-Control '3★'
    Assert-Record $raw 'rating = 3'
    Assert-Record $left 'rating = 3'
    Invoke-Menu '编辑(E)' '按评级选择' '3 星'
    Assert-Gallery 2 @('DSC_4301.NEF','DSC_4345.NEF')
    Invoke-Menu '图像(I)' '旋转 180°'
    Assert-Record $raw 'turns = 2'
    Assert-Record $left 'turns = 2'
    Invoke-Menu '显示(V)' '下一项*'
    Set-PhotoLabel 1
    Assert-Record $raw 'label = 1'
    Assert-Record $left 'label = 0'
    Invoke-Menu '编辑(E)' '按标签选择' '红色'
    Invoke-Control '4★'
    Assert-Record $raw 'rating = 4'
    Assert-Record $left 'rating = 3'
    Invoke-Menu '编辑(E)' '按评级选择' '3 星'
    Invoke-Control '5★'
    Assert-Record $left 'rating = 5'
    Assert-Record $raw 'rating = 4'
    Invoke-Menu '编辑(E)' '撤销调整*'
    Assert-Record $left 'rating = 3'
    Invoke-Menu '编辑(E)' '重做调整*'
    Assert-Record $left 'rating = 5'
    Write-Result 'PASS: disabled states, select all from none, matching ratings, rotate both RAWs, step resets multi-selection, red-only, exact rating, undo and redo.'
    Invoke-Menu '浏览器(B)' '显示子文件夹中的文件'
    Wait-ForControl '照片 DSC_4301.JPG'
    Assert-Gallery 4 @('DSC_4301.NEF','DSC_4301.JPG','DSC_4305.JPG','DSC_4345.NEF')
    Invoke-Menu '编辑(E)' '按文件类型选择' 'JPEG'
    Invoke-Control '2★'
    Assert-Record (Join-Path $subdir 'DSC_4301.JPG') 'rating = 2'
    Assert-Record (Join-Path $subdir 'DSC_4305.JPG') 'rating = 2'
    Assert-Record $left 'rating = 5'
    Assert-Record $raw 'rating = 4'
    Invoke-Menu '显示(V)' '刷新*'
    Wait-ForControl '已刷新当前文件夹及子文件夹*'
    Assert-Gallery 4 @('DSC_4301.NEF','DSC_4301.JPG','DSC_4305.JPG','DSC_4345.NEF')
    Invoke-Control '1★'
    Assert-Record (Join-Path $subdir 'DSC_4301.JPG') 'rating = 1'
    Assert-Record (Join-Path $subdir 'DSC_4305.JPG') 'rating = 1'
    Assert-Record $left 'rating = 5'
    Assert-Record $raw 'rating = 4'
    Invoke-Menu '浏览器(B)' '显示子文件夹中的文件'
    Assert-Gallery 2 @('DSC_4301.NEF','DSC_4345.NEF')
    Invoke-Menu '浏览器(B)' '添加到收藏夹'
    Invoke-Control '二级图库'
    Wait-ForControl '照片 DSC_4305.JPG'
    Invoke-Menu '浏览器(B)' '浏览文件夹' '后退'
    Wait-ForControl '照片 DSC_4345.NEF'
    Invoke-Menu '浏览器(B)' '浏览文件夹' '前进'
    Wait-ForControl '照片 DSC_4305.JPG'
    Write-Result 'PASS: recursive scan and F5 refresh, no false cross-folder pairing, JPEG-only selection, exit recursive mode, folder back and forward.'
    Invoke-Menu '窗口(W)' '显示相册'
    if(Find-Control '相册'){throw 'Album still visible'}
    Invoke-Menu '窗口(W)' '自定义工具栏' '工具栏 打印'
    if(Find-Control '工具栏显示'){Invoke-Control '窗口(W)'}
    if(Find-Control '打印'){throw 'Print command still visible'}
    Invoke-Menu '编辑(E)' '选项 Ctrl+K'
    Invoke-Control '保存独立设置'
    Wait-ForControl '已保存独立设置*'
    Close-Trial
    Start-Trial
    if((Find-Control '打印') -or (Find-Control '相册')){throw 'Window preferences lost'}
    Invoke-Control '二级图库'
    Invoke-Menu '浏览器(B)' '收藏夹' $dir.FullName
    Wait-ForControl '照片 DSC_4345.NEF'
    Invoke-Menu '浏览器(B)' '从收藏夹移除'
    Invoke-Menu '窗口(W)' '自定义工具栏' '恢复默认工具栏'
    Wait-ForControl '打印'
    Invoke-Menu '窗口(W)' '显示相册'
    Wait-ForControl '相册'
    Invoke-Control '照片 DSC_4345.NEF'
    Invoke-Menu '文件(F)' '另存为…*'
    Wait-ForControl '文件操作输入'
    $copy=Join-Path $dir '独立副本.NEF'
    (Find-Control '文件操作输入').GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($copy)
    Start-Sleep -Milliseconds 350
    Invoke-Control '确认文件操作'
    Wait-ForControl '照片 独立副本.NEF'
    Assert-Record $copy 'rating = 4'
    Assert-Record $copy 'turns = 2'
    if((Get-FileHash -LiteralPath $copy).Hash -ne $hash['DSC_4345.NEF']){throw 'Save As changed photo bytes'}
    Invoke-Control '1★'
    Assert-Record $copy 'rating = 1'
    Assert-Record $raw 'rating = 4'
    Write-Result 'PASS: Save As kept source bytes and current recipe, selected new copy, subsequent edits isolated.'
    $card=New-Item -ItemType Directory (Join-Path $run '模拟卡')
    $library=Join-Path $run '带调整导入'
    Copy-Item -LiteralPath $left -Destination $card
    Invoke-Menu '文件(F)' '对传输的照片应用编辑内容(A)'
    Wait-ForControl '导入来源目录'
    (Find-Control '导入来源目录').GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($card.FullName)
    Start-Sleep -Milliseconds 350
    (Find-Control '导入目标目录').GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($library)
    Start-Sleep -Milliseconds 350
    Invoke-Control '开始复制导入'
    Wait-ForControl '导入完成：复制 1，跳过重名 0，错误 0，套用调整 1 张，写入独立 XMP 0 份'
    $import=Join-Path $library 'DSC_4301.NEF'
    Assert-Record $import 'turns = 2'
    Assert-Record $import 'rating = 0'
    Assert-Record $import 'label = 0'
    if((Get-FileHash -LiteralPath $import).Hash -ne $hash['DSC_4301.NEF']){throw 'Adjusted import changed photo bytes'}
    Write-Result 'PASS: adjusted import copied original and created a separate recipe without review fields.'
    Close-Trial
    if((Get-Content (Join-Path $settings 'preferences.toml') -Raw) -notmatch 'favorites = \[\]'){throw 'Favorite was not removed'}
    foreach($n in $hash.Keys){
        $folder=if($n.EndsWith('.JPG')){$subdir}else{$dir}
        foreach($base in $folder,$Source){
            if((Get-FileHash -LiteralPath (Join-Path $base $n)).Hash -ne $hash[$n]){throw "Modified: $n"}
        }
    }
    Write-Result 'PASS: customized toolbar and album visibility survive restart, favorite can reopen and be removed, restored toolbar and all source hashes.'
} catch {
    if($proc -and !$proc.HasExited){Write-Host ((Get-Controls | ForEach-Object {$_.Current.Name} | Where-Object {$_} | Select-Object -First 30) -join ', ')}
    throw
} finally {
    Close-Trial
    Write-Output "Evidence: $($run.FullName)"
}
