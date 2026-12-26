. (Join-Path $PSScriptRoot 'trial-window.ps1')
function Write-Result($message){$message|Tee-Object -FilePath $log -Append}
function Get-Controls{
    $window=[NefKonTrialWindow]::Find($proc)
    if($window -eq [IntPtr]::Zero){return}
    $root=[Windows.Automation.AutomationElement]::FromHandle($window)
    $root.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
}
function Find-Control($name){ @(Get-Controls | Where-Object {$_.Current.Name -like $name})[0] }
function Wait-ForControl($name){
    $deadline=(Get-Date).AddSeconds(40)
    while((Get-Date) -lt $deadline){
        if($proc.HasExited){throw "App exited while waiting for $name"}
        if(Find-Control $name){return}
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
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=reference --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl 'RAW 显影*'
}
function Close-Trial{
    if($script:proc -and !$proc.HasExited){
        [void][NefKonTrialWindow]::Close($proc)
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

function Set-PhotoLabel([int]$Number,[string]$Picker='选择颜色标签'){
    Invoke-Control $Picker
    Wait-ForControl "标签 $Number *"
    Invoke-Control "标签 $Number *"
}
