#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$PhotoPath,[Parameter(Mandatory)][string]$EvidencePath,[int]$UiScale=175)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$source=(Resolve-Path -LiteralPath $PhotoPath).Path
$case=(New-Item -ItemType Directory (Join-Path (New-Item -ItemType Directory -Force $EvidencePath).FullName ('compact-'+[guid]::NewGuid().ToString('N')))).FullName
$photo=Join-Path $case (Split-Path $source -Leaf)
Copy-Item -LiteralPath $source -Destination $photo
$log=Join-Path $case 'menu-controls.log'
$sourceHash=(Get-FileHash -LiteralPath $source).Hash
$settings=Join-Path $case 'settings'
$start=[Diagnostics.ProcessStartInfo]::new($exe);$start.UseShellExecute=$false;$start.WorkingDirectory=Split-Path $exe
foreach($a in @('--engine=rust','--view=single','--ui=studio','--adjustments=workshop','--window-size=800x600',"--ui-scale=$UiScale",'--settings-dir',$settings,$photo)){[void]$start.ArgumentList.Add($a)}
$script:proc=[Diagnostics.Process]::Start($start)
try {
    Wait-ForControl '菜单';Invoke-Control '菜单'
    $categories=@('文件(F)','编辑(E)','浏览器(B)','图像(I)','调整(A)','显示(V)','窗口(W)','帮助(H)')
    foreach($name in $categories){Wait-ForControl $name}
    @(Get-Controls|ForEach-Object {$_.Current.Name})|Set-Content -LiteralPath (Join-Path $case 'compact-menu-control-tree.txt') -Encoding utf8
    Write-Result "PASS all eight compact menu categories"
    Invoke-Control '编辑(E)';Wait-ForControl '设置 Ctrl+K';Invoke-Control '设置 Ctrl+K'
    foreach($name in @('界面与辅助功能','工作区','照片查看','处理与元数据')){Wait-ForControl $name}
    foreach($name in @('工作区','照片查看','处理与元数据','界面与辅助功能')){Invoke-Control $name;Wait-ForControl '保存设置'}
    Write-Result 'PASS compact settings four accessible page names and save footer'
    if((Get-FileHash -LiteralPath $source).Hash-ne$sourceHash -or (Get-FileHash -LiteralPath $photo).Hash-ne$sourceHash){throw 'source image modified'}
    Write-Result 'PASS original and copied source unchanged'
}finally{Close-Trial}
Write-Host "Evidence: $case"
