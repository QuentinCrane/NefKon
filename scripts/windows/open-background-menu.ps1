# Executed only inside the isolated desktop by capture-background.py.
param([int]$TrialId,[string]$Menu,[string]$Log)
$ErrorActionPreference='Stop'
try {
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    . (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
    $proc=Get-Process -Id $TrialId
    $expected=(Resolve-Path (Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe')).Path
    if($proc.Path -ne $expected){throw 'Unexpected trial process'}
    $top=@{file='文件(F)';edit='编辑(E)';browser='浏览器(B)';image='图像(I)';adjust='调整(A)';view='显示(V)';window='窗口(W)';help='帮助(H)';tools='调整(A)';zoom='显示(V)'}
    # Search only the test window and avoid fetching unrelated gallery controls.
    function Find-Control($name) {
        $handle=[NefKonTrialWindow]::Find($proc)
        if($handle -eq [IntPtr]::Zero){return}
        $root=[Windows.Automation.AutomationElement]::FromHandle($handle)
        $query=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,$name)
        $root.FindFirst([Windows.Automation.TreeScope]::Descendants,$query)
    }
    Wait-ForControl '文件(F)'
    Invoke-Control $top[$Menu]
    if($Menu -eq 'tools'){Invoke-Control '定位调整工具 ⏵'}
    if($Menu -eq 'zoom'){Invoke-Control '界面缩放 ⏵'}
    $items=@{file='重命名照片 F2';edit='全选 Ctrl+A';browser='新建文件夹 Ctrl+N';image='旋转 180°';adjust='复制所有调整 Ctrl+Shift+C';view='刷新    F5';window='工具栏显示';help='反馈问题';tools='搜索工具    Ctrl+F';zoom='100%    Ctrl+Shift+0'}
    $item=Find-Control $items[$Menu]
    if(!$item){throw "Missing $($items[$Menu]) in $Menu"}
    Write-Result "Opened $Menu, found $($item.Current.Name) enabled=$($item.Current.IsEnabled)"
} catch {
    Write-Result ($_ | Out-String)
    throw
}
