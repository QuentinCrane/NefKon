#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$LabPath,[Parameter(Mandatory)][string]$AdapterPath,[Parameter(Mandatory)][string]$RawPath,[Parameter(Mandatory)][string]$SecondRaw,[Parameter(Mandatory)][string]$EvidencePath)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$lab=(Resolve-Path -LiteralPath $LabPath).Path
$adapter=(Resolve-Path -LiteralPath $AdapterPath).Path
$source=(Resolve-Path -LiteralPath $RawPath).Path;$second=(Resolve-Path -LiteralPath $SecondRaw).Path
$out=(New-Item -Type Directory -Force $EvidencePath).FullName
$run=(New-Item -Type Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-native-UI-'+[guid]::NewGuid().ToString('N')))).FullName
$settings=Join-Path $run 'settings';$raw=Join-Path $run (Split-Path $source -Leaf);$other=Join-Path $run (Split-Path $second -Leaf)
Copy-Item -LiteralPath $source -Destination $raw;Copy-Item -LiteralPath $second -Destination $other
$hash=(Get-FileHash $source).Hash;$hash2=(Get-FileHash $second).Hash
$log=Join-Path $out 'ui.log'
$trace=Join-Path $out 'preview.tsv';$savedTrace=$env:NEFKON_PREVIEW_TRACE;$env:NEFKON_PREVIEW_TRACE=$trace
function Dump([string]$label){
    @(Get-Controls|ForEach-Object {"$($_.Current.ControlType.ProgrammaticName) | $($_.Current.IsEnabled) | $($_.Current.IsOffscreen) | $($_.Current.Name)"}|Sort-Object)|Set-Content -LiteralPath (Join-Path $out "$label.txt") -Encoding utf8
}
function Wait-Name([string]$name,[string]$type='*',[int]$limit=35){
    $deadline=(Get-Date).AddSeconds($limit)
    do{
        $el=@(Get-Controls|Where-Object {$_.Current.Name -like $name -and $_.Current.ControlType.ProgrammaticName -like $type -and $_.Current.IsEnabled})|Select-Object -First 1
        if($el){return $el}
        if($proc.HasExited){throw "App exited waiting for $name"}
        Start-Sleep -Milliseconds 200
    }while((Get-Date)-lt$deadline)
    Dump 'failure';throw "No enabled UIA $type named $name"
}
function Click([string]$name,[string]$type='*'){
    $el=Wait-Name $name $type
    $action=$null
    if($el.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$action)){$action.Invoke()}
    elseif($el.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$action)){$action.Toggle()}
    elseif($el.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$action)){$action.Select()}
    else{throw "No action $name"}
    Start-Sleep -Milliseconds 350
}
function Search([string]$q){
    $el=Wait-Name '搜索调整工具' 'ControlType.Edit'
    $p=$null;if(!$el.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern,[ref]$p)){throw 'Search missing ValuePattern'}
    $p.SetValue($q);Start-Sleep -Milliseconds 350
}
function Start-App{
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--view=single --ui=studio --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl 'RAW 显影*'
}
function Wait-Ready([string]$temperature){[void](Wait-Name "当前色温 $temperature K");Start-Sleep -Milliseconds 400}
function Wait-Frame([string]$name,[string]$ev=""){
    $deadline=(Get-Date).AddSeconds(30)
    do{
        if(Test-Path -LiteralPath $trace){
            $rows=@(Get-Content -LiteralPath $trace|Where-Object {$_ -like "$($proc.Id)`t*" })
            $request=@($rows|Where-Object {$_ -match '	request	'})|Select-Object -Last 1
            if($request){
                $f=$request.Split("`t");$id=$f[1]
                if($f[3]-eq$name -and (!$ev -or $f[4]-eq"ev=$ev") -and @($rows|Where-Object {$_ -like "$($proc.Id)`t$id`taccept`t$name`tReady*"}).Count){return}
            }
        }
        Start-Sleep -Milliseconds 200
    }while((Get-Date)-lt$deadline)
    throw "No accepted current frame for $name"
}
function Set-Ev([double]$value){
    $el=Wait-Name 'EV' 'ControlType.Slider';$p=$null
    if(!$el.TryGetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern,[ref]$p)){throw 'EV missing RangeValue'}
    $p.SetValue($value);Start-Sleep -Milliseconds 250
}

try{
    & $lab provider-register $adapter (Join-Path $settings 'preferences.toml')
    if($LASTEXITCODE){throw 'Provider registration failed'}
    Start-App;Wait-Ready '4880';Dump 'common'
    [void](Wait-Name '原厂白平衡*');[void](Wait-Name '原厂优化校准*');[void](Wait-Name 'AI 去杂色')
    Write-Result 'PASS common native WB/PC and AI, actual 4880 K readback'
    Click '搜索工具' 'ControlType.Button'
    Search 'white balance';[void](Wait-Name '原厂白平衡*');Dump 'search-wb'
    Search 'picture control';[void](Wait-Name '原厂优化校准*');[void](Wait-Name '原厂高级设定*');Dump 'search-pc'
    $check=Wait-Name '对比度' 'ControlType.CheckBox';$toggle=$null
    if(!$check.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$toggle)){throw 'Native PC toggle pattern unavailable'}
    if($toggle.Current.ToggleState.ToString()-ne'Off'){throw 'New recipe should be unset'}
    $toggle.Toggle();Start-Sleep -Seconds 5
    $recipe=@(Get-ChildItem -LiteralPath $run -Recurse -File -Filter '*.toml'|Where-Object {(Get-Content -LiteralPath $_.FullName -Raw)-match '(?m)^native_pc_contrast\s*=\s*-3(?:\.0)?\s*$'})|Select-Object -First 1
    if(!$recipe){throw 'Native current-value toggle did not store -3'}
    Copy-Item -LiteralPath $recipe.FullName -Destination (Join-Path $out 'saved-recipe.toml')
    Write-Result 'PASS native optional checkbox initialized from actual -3 value and saved'
    Search 'D-Lighting';[void](Wait-Name '原厂动态 D-Lighting*');Dump 'search-adl'
    Search '去雾';[void](Wait-Name '原厂去雾' 'ControlType.CheckBox');Dump 'search-detail'
    Search '';[void](Wait-Name '原厂白平衡*')
    Write-Result 'PASS English and Chinese search reaches native panels; clearing restores common'
    $proc.Refresh();Write-Result "Working set $($proc.WorkingSet64), peak $($proc.PeakWorkingSet64) bytes"
    Close-Trial;Start-App;Wait-Ready '4880';Click '搜索工具' 'ControlType.Button';Search 'picture control'
    $check=Wait-Name '对比度' 'ControlType.CheckBox';$toggle=$null
    if(!$check.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$toggle) -or $toggle.Current.ToggleState.ToString()-ne'On'){throw 'Native PC toggle did not persist'}
    Write-Result 'PASS native setting retained after app close/reopen'
    $toggle.Toggle();Start-Sleep -Seconds 3;Search '';
    if((Test-Path -LiteralPath $recipe.FullName) -and (Get-Content -LiteralPath $recipe.FullName -Raw)-match 'native_pc_contrast\s*='){throw 'Native optional reset did not restore unset'}
    Write-Result 'PASS disabling native optional restores absent recipe rather than 0'
    # Exercise a not-yet-cached second photo, immediately supersede it, and
    # verify the old asynchronous capability cannot overwrite the new one.
    $a=Wait-Name '照片 DSC_4301.NEF' 'ControlType.Button'
    $z=Wait-Name '照片 DSC_4405.NEF' 'ControlType.Button'
    $pa=$null;$pz=$null
    if(!$a.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$pa) -or !$z.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$pz)){throw 'No thumbnail invoke'}
    for($i=0;$i-lt3;$i++){
        $pa.Invoke();Start-Sleep -Milliseconds 75;$pz.Invoke();Start-Sleep -Milliseconds 900
        Wait-Ready '4880'
        if(Find-Control '当前色温 5104 K'){throw 'Stale second-photo readback surfaced'}
    }
    Click '照片 DSC_4301.NEF' 'ControlType.Button';Wait-Ready '5104';Wait-Frame 'DSC_4301.NEF'
    Set-Ev 0.42;Wait-Frame 'DSC_4301.NEF' '+0.42'
    if(Find-Control '当前色温 4880 K'){throw 'Old first-photo capability remained'}
    Click '照片 DSC_4405.NEF' 'ControlType.Button';Wait-Ready '4880';Wait-Frame 'DSC_4405.NEF'
    Set-Ev -0.36;Wait-Frame 'DSC_4405.NEF' '-0.36'
    Click '照片 DSC_4301.NEF' 'ControlType.Button';Wait-Ready '5104';Wait-Frame 'DSC_4301.NEF'
    $ea=Wait-Name 'EV' 'ControlType.Slider';$range=$null;[void]$ea.TryGetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern,[ref]$range)
    if([math]::Abs($range.Current.Value-0.42)-gt0.02){throw 'Second source EV lost'}
    Click '照片 DSC_4405.NEF' 'ControlType.Button';Wait-Ready '4880';Wait-Frame 'DSC_4405.NEF'
    $ea=Wait-Name 'EV' 'ControlType.Slider';$range=$null;[void]$ea.TryGetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern,[ref]$range)
    if([math]::Abs($range.Current.Value+0.36)-gt0.02){throw 'First source EV lost'}
    Write-Result 'PASS separate selected-source EV values survived all intervening preview requests'
    Write-Result 'PASS rapid current-photo capability generation and two distinct source baselines'
    Close-Trial
    if((Get-FileHash $source).Hash-ne$hash -or (Get-FileHash $raw).Hash-ne$hash -or (Get-FileHash $second).Hash-ne$hash2 -or (Get-FileHash $other).Hash-ne$hash2){throw 'Original or trial RAW changed'}
    $latest=@{};$accepted=0
    foreach($line in Get-Content -LiteralPath $trace){
        $f=$line.Split("`t");if($f.Count-lt5){throw 'Malformed preview trace'}
        if($f[2]-eq'request'){$latest[$f[0]]="$($f[1])/$($f[3])"}
        if($f[2]-eq'accept'){
            if($latest[$f[0]]-ne"$($f[1])/$($f[3])"){throw "Stale preview accepted: $line"}
            if($f[4]-match 'Ready.* (\d+)x(\d+) hist=(\d+)'){
                if([long]$Matches[1]*[long]$Matches[2]-ne[long]$Matches[3]){throw "Histogram does not belong to accepted frame: $line"}
            }
            $accepted++
        }
    }
    if($accepted-lt4){throw 'Too few frame events for generation check'}
    Write-Result "PASS $accepted accepted preview events matched latest generation and source; ready histogram counts matched frame dimensions"
    Write-Result 'ALL_NATIVE_PHASE_UI_PASS'
}catch{Dump 'failure';Write-Result "FAIL: $_";throw}finally{
    try{Close-Trial}catch{if($script:proc -and !$script:proc.HasExited){Stop-Process -Id $script:proc.Id}}
    $env:NEFKON_PREVIEW_TRACE=$savedTrace
    $run|Set-Content -LiteralPath (Join-Path $out 'trial-path.txt') -Encoding utf8
}
exit 0
