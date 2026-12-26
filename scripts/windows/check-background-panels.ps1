# Started on the same isolated desktop as the test instance by capture-background.py.
param([int]$TrialId,[string]$OutputDir,[ValidateSet('arrange','restore','folders','reopen')][string]$Phase)
$ErrorActionPreference='Stop'
$log=Join-Path $OutputDir "$Phase.log"
try {
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    Add-Type -AssemblyName System.Windows.Forms
    . (Join-Path $PSScriptRoot 'monitor-test-windows.ps1')
    . (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
    $proc=Get-Process -Id $TrialId
    $expected=(Resolve-Path (Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe')).Path
    if($proc.Path -ne $expected){throw 'Unexpected trial process'}
    $rootTitle='NefKon   /   影像工作区'
    $adjust='NefKon · 独立调整 / 信息'
    $browser='NefKon · 独立浏览器 / 胶片'
    $compare='NefKon · 第二张照片'
    function Get-TrialHandle($title){
        $deadline=(Get-Date).AddSeconds(20)
        do {
            $h=[SatelliteTest]::Find($proc.Id,$title)
            if($h -ne [IntPtr]::Zero){return $h}
            Start-Sleep -Milliseconds 100
        }while(!$proc.HasExited -and (Get-Date) -lt $deadline)
        throw "Window not found: $title"
    }
    function Get-Controls {
        $element=[Windows.Automation.AutomationElement]::FromHandle($script:handle)
        $element.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
    }
    function Invoke-PanelMenu($item){
        $script:handle=$root
        Invoke-Control '窗口(W)'
        Invoke-Control '多显示器工作区*'
        Invoke-Control $item
    }
    $root=Get-TrialHandle $rootTitle
    $script:handle=$root
    Write-Result "Found own window $root"
    if($Phase -eq 'folders' -or $Phase -eq 'reopen'){
        Wait-ForControl 'RAW 显影*'
        if($Phase -eq 'folders'){
            $disks=@([System.IO.Directory]::GetLogicalDrives())
            foreach($disk in $disks){ Wait-ForControl ('浏览磁盘 '+$disk.Substring(0,2)) }
            Write-Result "PASS drives $disks"
            $systemDisk=$env:SystemDrive
            Invoke-Control "浏览磁盘 $systemDisk"
            Wait-ForControl "$systemDisk\"
            Wait-ForControl '照片 DSC_4301.NEF'
            Write-Result 'PASS drive browse preserves photo'
            Invoke-Control '浏览…'
            $dialog=Get-TrialHandle '选择照片文件夹'
            [void][SatelliteTest]::PostMessage($dialog,16,[IntPtr]::Zero,[IntPtr]::Zero)
            Start-Sleep -Milliseconds 800
            Wait-ForControl '照片 DSC_4301.NEF'
            Write-Result 'PASS cancel retains current image'
            Invoke-Control '浏览…'
            $dialog=Get-TrialHandle '选择照片文件夹'
            $script:handle=$dialog
            Wait-ForControl '选片测试'
            $item=Get-Controls | Where-Object {$_.Current.Name -eq '选片测试' -and $_.Current.ControlType -eq [Windows.Automation.ControlType]::ListItem} | Select-Object -First 1
            $item.GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select()
            Start-Sleep -Milliseconds 350
            # Direct the standard IDOK command only to this process's verified picker.
            if(![SatelliteTest]::PostMessage($dialog,0x111,[IntPtr]1,[IntPtr]::Zero)){throw 'Picker could not confirm selection'}
            Start-Sleep -Milliseconds 850
            if([SatelliteTest]::Find($proc.Id,'选择照片文件夹') -ne [IntPtr]::Zero){throw 'Picker did not close'}
            $script:handle=$root
            Wait-ForControl '照片 DSC_4345.NEF'
            Wait-ForControl 'RAW 显影*'
            Write-Result 'PASS native folder picker selects Unicode subfolder'
            $fit=(Find-Control '缩放倍率 *').Current.Name
            Invoke-Control '照片画布*'
            Wait-ForControl '缩放倍率 100%'
            Invoke-Control '照片画布*'
            Wait-ForControl $fit
            Write-Result "PASS photo click $fit -> 100% -> $fit"
            Invoke-Control 'Lightroom 调整布局'
            Wait-ForControl '数值 白色色阶'
            Invoke-Control '尼康工坊 调整布局'
            Wait-ForControl '高级设定'
            Invoke-Control 'Lightroom 调整布局'
            Wait-ForControl '数值 色温'
            Write-Result 'PASS switch both layouts'
        }else{
            Wait-ForControl '数值 白色色阶'
            Write-Result 'PASS persistent Lightroom layout on restart'
            function Get-EvSlider {
                $item=Get-Controls | Where-Object {$_.Current.Name -eq 'EV' -and $_.Current.ControlType -eq [Windows.Automation.ControlType]::Slider} | Select-Object -First 1
                if(!$item){throw 'Missing exposure slider'}
                $item.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern)
            }
            (Get-EvSlider).SetValue(0.75)
            Start-Sleep -Milliseconds 1100
            Invoke-Control '尼康工坊 调整布局'
            Wait-ForControl '高级设定'
            if([Math]::Abs((Get-EvSlider).Current.Value - 0.75) -gt 0.001){throw 'Exposure lost on switching'}
            Invoke-Control '编辑(E)'
            Invoke-Control '撤销调整*'
            Invoke-Control 'Lightroom 调整布局'
            Wait-ForControl '数值 白色色阶'
            if([Math]::Abs((Get-EvSlider).Current.Value) -gt 0.001){throw 'Undo lost on switching'}
            Write-Result 'PASS Lightroom +0.75 EV -> workshop +0.75 -> undo -> Lightroom 0.00 EV'
            (Get-EvSlider).SetValue(0.5)
            Start-Sleep -Milliseconds 1000
            Invoke-Control '照片 DSC_4345.NEF'
            Wait-ForControl '上一张设置'
            Invoke-Control '上一张设置'
            if([Math]::Abs((Get-EvSlider).Current.Value - 0.5) -gt 0.001){throw 'Previous adjustment not applied'}
            Invoke-Control '复位'
            if([Math]::Abs((Get-EvSlider).Current.Value) -gt 0.001){throw 'Reset failed'}
            Write-Result 'PASS fixed previous and reset actions'
        }
        [void][SatelliteTest]::PostMessage($root,16,[IntPtr]::Zero,[IntPtr]::Zero)
        exit 0
    }
    if($Phase -eq 'arrange'){
        Wait-ForControl 'RAW 显影*'
        $studio=[bool](Find-Control '单图工作区')
        if($studio) {
            Invoke-Control '图库工作区'
            Wait-ForControl '缩略图列表'
            Invoke-Control '对比工作区'
            Wait-ForControl '比较选项*'
            Invoke-Control '单图工作区'
            Wait-ForControl '适合窗口'
            if(Find-Control '比较选项*'){throw 'Comparison still visible'}
            Invoke-Control '折叠或展开导航栏'
            if(Find-Control '文件夹'){throw 'Navigation still visible'}
            Invoke-Control '折叠或展开导航栏'
            Wait-ForControl '文件夹'
            Write-Result 'PASS studio page navigation and left panel toggle'
        }
        Invoke-Control '调整(A)'
        Invoke-Control '定位调整工具*'
        Invoke-Control '曝光补偿'
        if($studio){Wait-ForControl '增加 EV'}else{Wait-ForControl 'EV 增加'}
        if(Find-Control '高级设定'){throw 'Unrelated picture settings visible in exposure search'}
        Invoke-Control '全部'
        Wait-ForControl '高级设定'
        Write-Result 'PASS exposure tool shortcut, filtered controls and restored inspector'
        Invoke-PanelMenu '分离调整 / 信息'
        Invoke-PanelMenu '分离浏览器 / 胶片'
        Invoke-PanelMenu '分离双屏第二张照片'
        Invoke-PanelMenu '自动排列到副屏'
    }
    $windows=@($adjust,$browser,$compare | ForEach-Object {Get-TrialHandle $_})
    Start-Sleep -Milliseconds 1800
    $primary=[SatelliteTest]::Monitor($root)
    $rects=@()
    foreach($win in $windows) {
        $screen=[SatelliteTest]::Monitor($win)
        $r=[SatelliteTest]::Bounds($win)
        Write-Result "Window $win on $screen [$($r.L),$($r.T),$($r.R),$($r.B)]"
        if($screen -eq $primary){throw 'Satellite covers main screen'}
        foreach($prior in $rects){
            if($prior.L -lt $r.R -and $prior.R -gt $r.L -and $prior.B -gt $r.T -and $prior.T -lt $r.B){
                throw 'Satellite windows overlap'
            }
        }
        $rects+=$r
    }
    $layout=Join-Path $OutputDir 'windows.csv'
    if($Phase -eq 'arrange'){
        $rects | Select-Object L,T,R,B | Export-Csv -LiteralPath $layout
        Invoke-PanelMenu '记住当前多屏布局'
        Wait-ForControl '多屏布局已保存'
    }else{
        $saved=@(Import-Csv -LiteralPath $layout)
        foreach($i in 0..2){foreach($edge in 'L','T','R','B'){
            if([Math]::Abs($rects[$i].$edge - [int]$saved[$i].$edge) -gt 2){throw "Placement changed $i $edge"}
        }}
        Invoke-PanelMenu '全部收回主窗口'
        Wait-ForControl '调整'
        foreach($title in $adjust,$browser,$compare){
            if([SatelliteTest]::Find($proc.Id,$title) -ne [IntPtr]::Zero){throw "Still open: $title"}
        }
    }
    Write-Result "PASS $Phase"
    [void][SatelliteTest]::PostMessage($root,16,[IntPtr]::Zero,[IntPtr]::Zero)
}catch{
    "$_ $($_.ScriptStackTrace)" | Add-Content -LiteralPath $log
    exit 1
}
