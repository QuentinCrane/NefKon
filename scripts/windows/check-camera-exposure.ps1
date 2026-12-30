#Requires -Version 7.2
# Replays original, outbound and NX-saved packets using disposable copies.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Cases,
    [switch]$Rename,
    [switch]$Move,
    [string]$DestinationRoot,
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
    [ValidateSet('Exposure','Selection','Both','InitialSelection','InitialBoth','InitialGainOnly')][string]$Scope='Exposure'
)
$ErrorActionPreference='Stop'
if($Rename -and $Move){throw 'Choose either -Rename or -Move'}
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-camera-exposure-'+[guid]::NewGuid().ToString('N')))
$settings=Join-Path $run 'settings'
$log=Join-Path $run 'results.txt'
$selection=$Scope -ne 'Exposure'
$exposure=$Scope -notin 'Selection','InitialSelection'
$initial=$Scope -like 'Initial*'
$title=if(!$selection){'仅曝光'}elseif(!$exposure){'仅评级和标签'}else{'曝光、评级和标签'}
$inputDir=if($selection -and !$initial){'Selection\Photos'}else{'Photos'}
$responseDir=switch($Scope){
    'InitialSelection' {'OriginSelection'}
    'InitialBoth' {'OriginCombined'}
    'InitialGainOnly' {'OriginEvOnly'}
    'Exposure' {'InteropReturn'}
    default {'SelectionReturn'}
}
$outboundDir=if($Scope -eq 'Selection'){'MarksOnly'}else{'Forward'}
$sendDir=if($Scope -eq 'InitialGainOnly'){'OriginCombined'}else{$responseDir}
$localLabel=if($selection){6}else{9}
$targets=[ordered]@{
    '1017'='0.50'; '1325'='-0.50'; '2249'='0.75'; '2251'='-0.75'; '3582'='0.25'
    '3648'='-0.25'; '4136'='1.00'; '5812'='0.35'; '6617'='-1.00'; '7765'='1.25'; '7768'='-1.25'
}
function Start-ExposureTrial {
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl 'RAW 显影*'
}
function Assert-LocalRecipe([decimal]$value,[int]$stars,[int]$label){
    # Compare the stored f32, not the decimal spelling emitted by the TOML serializer.
    $text=([IO.File]::ReadAllText($recipe) -split '(?m)^\[edits\]',2)[1] -split '(?m)^\[',2
    $text=$text[0]
    if($text -notmatch '(?m)^ev = (-?[\d.]+)\s*$' -or [single]$Matches[1] -ne [single]$value -or
        $text -notmatch "(?m)^rating = $stars\s*$" -or $text -notmatch "(?m)^label = $label\s*$" -or
        $text -notmatch '(?m)^saturation = 0\.5\s*$'){throw "Unexpected local settings for $id, expected $value EV, rating $stars, label $label"}
}
Write-Host "Evidence: $run"
foreach($id in $targets.Keys){
    $name="DSC_$id.NEF"
    $original=Join-Path $Cases "$inputDir\$name"
    $inputSidecar=Join-Path $Cases "$inputDir\NKSC_PARAM\$name.nksc"
    $sent=Join-Path $Cases "$sendDir\$outboundDir\$name.nksc"
    $received=Join-Path $Cases "$responseDir\Photos\NKSC_PARAM\$name.nksc"
    $localEv=if($exposure){$targets[$id]}else{'2.50'}
    $incomingEv=if($exposure){[decimal]::Parse($localEv,[cultureinfo]::InvariantCulture)+0.01d}else{2.50d}
    $photoHash=(Get-FileHash -LiteralPath $original).Hash
    $before=(Get-FileHash -LiteralPath $inputSidecar).Hash
    $after=(Get-FileHash -LiteralPath $received).Hash
    $expected=(Get-FileHash -LiteralPath $sent).Hash
    if($before -eq $expected -or $expected -eq $after){throw "Missing distinct packets for $id"}
    $folder=New-Item -ItemType Directory -Path (Join-Path $run $id)
    $raw=Join-Path $folder $name
    $packet=Join-Path (New-Item -ItemType Directory (Join-Path $folder 'NKSC_PARAM')) "$name.nksc"
    $recipe=Join-Path (New-Item -ItemType Directory (Join-Path $folder 'NefKon Edits')) "$name.toml"
    Copy-Item -LiteralPath $original -Destination $raw
    Copy-Item -LiteralPath $inputSidecar -Destination $packet
    @('version = 2','[edits]','rating = 4',"label = $localLabel",('ev = '+$localEv),'saturation = 0.5') |
        Set-Content -LiteralPath $recipe -Encoding ascii
    try {
        Start-ExposureTrial
        if($id -eq '1017'){
            Wait-ForControl '自动同步已关联的 NEF'
            Invoke-Control '自动同步已关联的 NEF'
        }
        if((Get-FileHash -LiteralPath $packet).Hash -ne $before){throw "Unlinked write for $id"}
        Invoke-Control '编辑(E)'
        Invoke-Control '核对尼康旁文件…'
        Wait-ForControl '确认关联当前照片 · 仅曝光'
        $choices=@(Get-Controls | ForEach-Object {$_.Current.Name})
        if($id -ne '5812' -and $choices -contains '仅曲线'){throw "Unsupported curve scope for $id"}
        if($choices -notcontains '仅评级和标签' -or $choices -notcontains '曝光、评级和标签'){throw "Missing selection scope for $id"}
        if(($initial -or !$selection) -and !($choices -like '可从本地星级和颜色标签*')){
            throw "Missing first-write notice for $id"
        }
        if($selection){Invoke-Control $title}
        if($initial){
            Wait-ForControl '首次建立选片记录*'
            if(Find-Control '以尼康记录更新本地并关联'){throw "Cannot import absent marks for $id"}
        }
        Invoke-Control "确认关联当前照片 · $title"
        if($initial){Invoke-Control '备份并创建选片记录'}else{Invoke-Control '备份并写入尼康旁文件'}
        Wait-ForControl '已写入尼康旁文件*'
        if((Get-FileHash -LiteralPath $packet).Hash -ne $expected){throw "Wrong outgoing packet for $id"}
        $backup=Join-Path $settings "ExposureSync\backups\$photoHash\$before.nksc"
        if((Get-FileHash -LiteralPath $backup).Hash -ne $before){throw "Invalid backup for $id"}
        Assert-LocalRecipe ([decimal]$localEv) 4 $localLabel
    }finally{ Close-Trial }
    if($Rename -or $Move){
        $new=if($Move){$name}else{"续修_$id.NEF"}
        $targetFolder=if($Move -and $DestinationRoot){
            New-Item -ItemType Directory (Join-Path (Resolve-Path -LiteralPath $DestinationRoot).Path ("NefKon-已选-$id-"+[guid]::NewGuid().ToString('N')))
        }elseif($Move){New-Item -ItemType Directory -Path (Join-Path $folder '已选')}else{$folder}
        Write-Host "Destination: $targetFolder"
        $value=if($Move){$targetFolder.FullName}else{$new}
        $verb=if($Move){'移动'}else{'重命名'}
        $menu=if($Move){'移动照片到文件夹'}else{'重命名照片 F2'}
        $location=if($Move){'在新文件夹中'}else{'在新文件名下'}
        $saved=(Get-FileHash -LiteralPath $recipe).Hash
        try {
            Start-ExposureTrial
            Invoke-Control '浏览器(B)'
            Invoke-Control $menu
            Wait-ForControl '文件操作输入'
            $edit=@(Get-Controls | Where-Object {
                $_.Current.Name -eq '文件操作输入' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit'
            })[0]
            $edit.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($value)
            Start-Sleep -Milliseconds 300
            if((Find-Control '确认文件操作').Current.IsEnabled){throw "Missing consent for $id"}
            Invoke-Control "同时${verb}这张 NEF 的尼康旁文件"
            if((Find-Control '确认文件操作').Current.IsEnabled){throw "Missing link confirmation for $id"}
            Invoke-Control "${location}保留同步关联 · $title"
            if($id -eq '1017'){
                if(!(Find-Control '确认文件操作').Current.IsEnabled){throw 'Both confirmations should enable submission'}
                foreach($v in @("$value.tmp",$value)){
                    $field=@(Get-Controls | Where-Object {
                        $_.Current.Name -eq '文件操作输入' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit'
                    })[0]
                    $field.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($v)
                    Start-Sleep -Milliseconds 400
                    if((Find-Control '确认文件操作').Current.IsEnabled){throw 'Consent carried over to another path'}
                }
                Invoke-Control "同时${verb}这张 NEF 的尼康旁文件"
                Invoke-Control "${location}保留同步关联 · $title"
            }
            Invoke-Control '确认文件操作'
            Wait-ForControl "已${verb}*$new"
        }finally{ Close-Trial }
        foreach($old in $raw,$packet,$recipe){
            if(Test-Path -LiteralPath $old){throw "Old path still present $old"}
        }
        $raw=Join-Path $targetFolder $new
        $packet=Join-Path $targetFolder "NKSC_PARAM\$new.nksc"
        $recipe=Join-Path $targetFolder "NefKon Edits\$new.toml"
        if((Get-FileHash -LiteralPath $recipe).Hash -ne $saved -or
           (Get-FileHash -LiteralPath $packet).Hash -ne $expected -or
           (Get-FileHash -LiteralPath $backup).Hash -ne $before){throw "Relocation changed records for $id"}
    }
    Copy-Item -LiteralPath $received -Destination $packet -Force
    try {
        Start-ExposureTrial
        if($selection -and $Scope -ne 'InitialGainOnly'){
            Assert-LocalRecipe $incomingEv 3 7
        }else{
            Assert-LocalRecipe $incomingEv 4 $localLabel
        }
        if((Get-FileHash -LiteralPath $packet).Hash -ne $after){throw "Changed return for $id"}
    }finally{ Close-Trial }
    if((Get-FileHash -LiteralPath $raw).Hash -ne $photoHash -or
       (Get-FileHash -LiteralPath $original).Hash -ne $photoHash -or
       (Get-FileHash -LiteralPath $inputSidecar).Hash -ne $before){throw "Changed input for $id"}
    Write-Result "PASS $id $Scope, rename=$Rename, move=$Move, exact outbound and backup, automatic return, unrelated edits preserved."
}
