[CmdletBinding()]
param(
    [string]$ExePath=(Join-Path $PSScriptRoot '..\target\release\nefkon.exe'),
    [string]$Source=(Join-Path $PSScriptRoot '..\samples'),
    [string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-reference')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$tree=New-Item -ItemType Directory -Path (Join-Path $run '多级目录')
1..405 | ForEach-Object { [void][IO.Directory]::CreateDirectory((Join-Path $tree ('A{0:D3}' -f $_))) }
$dir=New-Item -ItemType Directory -Path (Join-Path $tree '照片副本')
$other=[IO.Directory]::CreateDirectory((Join-Path $dir '待选分支\二级目录\三级图库'))
Copy-Item -LiteralPath (Join-Path $Source 'DSC_4305.JPG') -Destination $other
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$hash=@{}
foreach($n in 'DSC_4301.NEF','DSC_4345.NEF'){
    $file=Join-Path $Source $n
    $hash[$n]=(Get-FileHash -LiteralPath $file).Hash
    Copy-Item -LiteralPath $file -Destination $dir
}
$raw=Join-Path $dir 'DSC_4345.NEF'
$recipe=Join-Path $dir 'NefKon Edits\DSC_4345.NEF.toml'
function Write-Result($message){$message|Tee-Object -FilePath $log -Append}
function Get-Controls{
    $script:proc.Refresh()
    $root=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
    $root.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
}
function Find-Control($name){ @(Get-Controls | Where-Object {$_.Current.Name -like $name})[0] }
function Wait-ForControl($name){
    $deadline=(Get-Date).AddSeconds(40)
    while((Get-Date) -lt $deadline){
        if($proc.HasExited){throw "App exited while waiting for $name"}
        if($proc.MainWindowHandle -ne 0 -and (Find-Control $name)){return}
        $proc.Refresh()
        Start-Sleep -Milliseconds 200
    }
    throw "Not found: $name"
}
function Invoke-Control($name){
    Write-Host "Click $name"
    $el=Find-Control $name
    if(!$el -or !$el.Current.IsEnabled){throw "Missing or disabled: $name"}
    $action=$null
    if($el.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$action)){$action.Invoke()}
    elseif($el.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$action)){$action.Toggle()}
    elseif($el.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$action)){$action.Select()}
    else{throw "Cannot activate $name"}
    Start-Sleep -Milliseconds 450
}
function Start-Trial{
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl 'RAW 显影*'
}
function Close-Trial{
    if($script:proc -and !$proc.HasExited){
        [void]$proc.CloseMainWindow()
        if(!$proc.WaitForExit(12000)){throw 'Trial did not close normally'}
    }
}
function Assert-Gallery([int]$count,[string[]]$required){
    $items=@(Get-Controls | ForEach-Object {$_.Current.Name} | Where-Object {$_ -like '照片 DSC_*'})
    if($items.Count -ne $count){throw "Expected $count items, got $($items.Count): $items"}
    foreach($n in $required){
        if($items -notcontains "照片 $n"){throw "Missing $n in $items"}
    }
}
function Set-PhotoFilter($name){
    if(!(Find-Control '关闭筛选菜单')){Invoke-Control '筛选与排序'}
    Invoke-Control $name
    if(Find-Control '关闭筛选菜单'){Invoke-Control '关闭筛选菜单'}
}
try{
    Start-Trial
    foreach($name in '导航','收藏夹','文件夹','筛选与排序','胶片显示窗格','全屏','适合窗口','100% 原尺寸','3★','切换照片保护'){
        if(!(Find-Control $name)){throw "Control missing: $name"}
    }
    Invoke-Control '收藏夹'
    Wait-ForControl '收藏当前目录'
    Invoke-Control '收藏夹'
    Invoke-Control '文件夹'
    Invoke-Control '文件夹'
    Invoke-Control '导航'
    Invoke-Control '导航'
    Wait-ForControl '展开文件夹 待选分支'
    Invoke-Control '展开文件夹 待选分支'
    Wait-ForControl '展开文件夹 二级目录'
    Invoke-Control '展开文件夹 二级目录'
    Wait-ForControl '三级图库'
    Assert-Gallery 2 @('DSC_4301.NEF','DSC_4345.NEF')
    Invoke-Control '收起文件夹 待选分支'
    if(Find-Control '三级图库'){throw 'Collapsed descendant still visible'}
    Invoke-Control '展开文件夹 待选分支'
    Wait-ForControl '三级图库'
    Assert-Gallery 2 @('DSC_4301.NEF','DSC_4345.NEF')
    Invoke-Control '三级图库'
    Wait-ForControl '照片 DSC_4305.JPG'
    Assert-Gallery 1 @('DSC_4305.JPG')
    Invoke-Control '收起文件夹 照片副本'
    Assert-Gallery 1 @('DSC_4305.JPG')
    Invoke-Control '展开文件夹 照片副本'
    Wait-ForControl '三级图库'
    Invoke-Control '照片副本'
    Wait-ForControl '照片 DSC_4345.NEF'
    Invoke-Control '照片 DSC_4345.NEF'
    Wait-ForControl 'RAW 显影*'
    Write-Result 'PASS: selected directory after 405 siblings, nested expand/collapse, retained branches, separate folder navigation.'
    Invoke-Control '胶片显示窗格'
    Invoke-Control '底部胶片'
    if(Find-Control '左侧胶片'){Invoke-Control '胶片显示窗格'}
    Wait-ForControl '照片 DSC_4345.NEF'
    Invoke-Control '胶片显示窗格'
    Invoke-Control '左侧胶片'
    if(Find-Control '底部胶片'){Invoke-Control '胶片显示窗格'}
    Invoke-Control '上一项'
    Wait-ForControl 'RAW 显影*'
    Invoke-Control '下一项'
    Wait-ForControl 'RAW 显影*'
    if(Test-Path -LiteralPath $recipe){throw 'Browsing changed a recipe'}
    Write-Result 'PASS: default reference layout, navigation, filmstrip placement and previous/next.'
    Invoke-Control '3★'
    Invoke-Control '红点'
    Invoke-Control '切换照片保护'
    Start-Sleep -Milliseconds 800
    $record=Get-Content -LiteralPath $recipe -Raw
    foreach($line in 'rating = 3','red = true','protected = true'){
        if(!$record.Contains($line)){throw "Recipe missing $line"}
    }
    if(Test-Path -LiteralPath (Join-Path $dir 'NefKon Edits\DSC_4301.NEF.toml')){throw 'Wrong photo edited'}
    Write-Result 'PASS: rating, red label and independent protection saved only to the selected portrait.'
    Invoke-Control '收起工具栏'
    Wait-ForControl '展开工具栏'
    Invoke-Control '编辑(E)'
    Invoke-Control '选项 Ctrl+K'
    Invoke-Control '保存独立设置'
    Wait-ForControl '已保存独立设置*'
    Close-Trial
    if((Get-Content (Join-Path $settings 'preferences.toml') -Raw) -notmatch 'show_toolbar = false'){throw 'Toolbar setting not persisted'}
    Start-Trial
    Wait-ForControl '展开工具栏'
    if(Find-Control '导入'){throw 'Hidden toolbar is still visible'}
    Invoke-Control '展开工具栏'
    Wait-ForControl '收起工具栏'
    Wait-ForControl '导入'
    Write-Result 'PASS: toolbar visibility restored after relaunch, reopened without losing commands.'
    Close-Trial
    foreach($n in $hash.Keys){
        foreach($folder in $dir,$Source){
            if((Get-FileHash -LiteralPath (Join-Path $folder $n)).Hash -ne $hash[$n]){throw "Modified: $n"}
        }
    }
    Write-Result 'PASS: original and duplicate SHA-256 fingerprints unchanged.'
    $dir=New-Item -ItemType Directory -Path (Join-Path $run '配对筛选')
    $settings=Join-Path $run 'filter-settings'
    $raw=Join-Path $dir 'DSC_4345.NEF'
    $pairs=@('4301','4333','4335','4345','4356','4365','4376','4387','4393','4405')
    $merged=@($pairs | ForEach-Object {"DSC_$_.NEF"}) + 'DSC_4305.JPG'
    $all=$merged + @($pairs | ForEach-Object {"DSC_$_.JPG"})
    foreach($n in $all){
        $file=Join-Path $Source $n
        $hash[$n]=(Get-FileHash -LiteralPath $file).Hash
        Copy-Item -LiteralPath $file -Destination $dir
    }
    Start-Trial
    Assert-Gallery 11 $merged
    Invoke-Control '合并 RAW + JPEG'
    Assert-Gallery 21 $all
    Invoke-Control '合并 RAW + JPEG'
    Assert-Gallery 11 $merged
    Invoke-Control '照片 DSC_4345.NEF'
    Invoke-Control '3★'
    Invoke-Control '红点'
    Invoke-Control '照片 DSC_4335.NEF'
    Invoke-Control '红点'
    Set-PhotoFilter '红标'
    Assert-Gallery 2 @('DSC_4345.NEF','DSC_4335.NEF')
    Set-PhotoFilter '三星'
    Assert-Gallery 1 @('DSC_4345.NEF')
    Set-PhotoFilter '清除筛选'
    Assert-Gallery 11 $merged
    Invoke-Control '照片 DSC_4301.NEF'
    Invoke-Control '4★'
    Invoke-Control '红点'
    Set-PhotoFilter '红标'
    Assert-Gallery 3 @('DSC_4301.NEF','DSC_4335.NEF','DSC_4345.NEF')
    Set-PhotoFilter '三星'
    Assert-Gallery 1 @('DSC_4345.NEF')
    Close-Trial
    foreach($n in $all){
        foreach($folder in $dir,$Source){
            if((Get-FileHash -LiteralPath (Join-Path $folder $n)).Hash -ne $hash[$n]){throw "Modified: $n"}
        }
    }
    Write-Result 'PASS: 21 files, 10 pairs and one JPEG, split/merge 11/21/11, red/exactly three/clear 2/1/11, four-star exclusion, SHA-256 unchanged.'
} finally {
    Close-Trial
    Write-Output "Evidence: $($run.FullName)"
}
