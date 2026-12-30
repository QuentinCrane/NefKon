#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Cases,
    [string]$DestinationRoot,
    [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ('NefKon-batch-move-'+[guid]::NewGuid().ToString('N')))
Write-Host "Evidence: $run"
$log="$run\results.txt"
$settings="$run\settings"
$source=New-Item -ItemType Directory "$run\原片"
$dest=if($DestinationRoot){
    New-Item -ItemType Directory (Join-Path (Resolve-Path -LiteralPath $DestinationRoot).Path ("NefKon-归档-"+[guid]::NewGuid().ToString('N')))
}else{New-Item -ItemType Directory "$run\归档"}
Write-Host "Destination: $dest"
$edits=New-Item -ItemType Directory "$source\NefKon Edits"
$nksc=New-Item -ItemType Directory "$source\NKSC_PARAM"
$hash=@{}
foreach($id in 1017,1325,2249,2251){
    $orig="$Cases\Selection\Photos\DSC_$id.NEF"
    $hash[$id]=(Get-FileHash -LiteralPath $orig).Hash
    Copy-Item -LiteralPath $orig -Destination $source
}
$name='DSC_1017.NEF'
Copy-Item -LiteralPath "$Cases\Selection\Photos\NKSC_PARAM\$name.nksc" -Destination $nksc
@('version = 2','[edits]','ev = 0.5','rating = 4','label = 6','saturation = 0.5')|Set-Content "$edits\$name.toml" -Encoding ascii
@('version = 2','[edits]','protected = true')|Set-Content "$edits\DSC_2251.NEF.toml" -Encoding ascii
Set-Content "$dest\DSC_2249.NEF" 'occupied' -Encoding ascii
$foreign=(Get-FileHash "$dest\DSC_2249.NEF").Hash
function Open-MoveTrial($photo){
    $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --settings-dir "'+$settings+'" "'+$photo+'"') -WindowStyle Hidden -PassThru
    Wait-ForControl 'RAW 显影*'
}
try{
    Open-MoveTrial "$source\$name"
    Invoke-Control '自动同步已关联的 NEF'
    Invoke-Control '编辑(E)'
    Invoke-Control '核对尼康旁文件…'
    Wait-ForControl '确认关联当前照片 · 仅曝光'
    Invoke-Control '曝光、评级和标签'
    Invoke-Control '确认关联当前照片 · 曝光、评级和标签'
    Invoke-Control '备份并写入尼康旁文件'
    Wait-ForControl '已写入尼康旁文件*'
}finally{Close-Trial}
$sent=(Get-FileHash "$Cases\SelectionReturn\Forward\$name.nksc").Hash
if((Get-FileHash "$nksc\$name.nksc").Hash -ne $sent){throw 'Unexpected outbound packet'}
try{
    Open-MoveTrial "$source\$name"
    Invoke-Control '编辑(E)'
    Invoke-Control '全选 Ctrl+A'
    Invoke-Control '浏览器(B)'
    Invoke-Control '移动照片到文件夹'
    Wait-ForControl '移动目标文件夹'
    $inputField=@(Get-Controls | Where-Object {
        $_.Current.Name -eq '移动目标文件夹' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit'
    })[0]
    $inputField.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($dest.FullName)
    Start-Sleep -Milliseconds 400
    Invoke-Control '检查移动目标'
    Wait-ForControl '确认移动 2 张'
    if((Find-Control '确认移动 2 张').Current.IsEnabled){throw 'Missing consent'}
    Invoke-Control '同时移动 *DSC_1017.NEF.nksc'
    if((Find-Control '确认移动 2 张').Current.IsEnabled){throw 'Missing scope confirmation'}
    Invoke-Control '保留同步关联 · 曝光、评级和标签'
    Invoke-Control '确认移动 2 张'
    Wait-ForControl '已移动 2 张，共选中 4 张，失败 0 张，跳过或未执行 2 张'
}finally{Close-Trial}
foreach($id in 1017,1325,2249,2251){
    $folder=if($id -in 1017,1325){$dest}else{$source}
    if((Get-FileHash "$folder\DSC_$id.NEF").Hash -ne $hash[$id]){throw "Changed photo $id"}
}
foreach($path in "$source\$name","$source\DSC_1325.NEF","$edits\$name.toml","$nksc\$name.nksc","$dest\DSC_2251.NEF"){
    if(Test-Path -LiteralPath $path){throw "Unexpected path $path"}
}
if((Get-FileHash "$dest\DSC_2249.NEF").Hash -ne $foreign){throw 'Overwritten target'}
$packet="$dest\NKSC_PARAM\$name.nksc"
if((Get-FileHash $packet).Hash -ne $sent){throw 'Changed sidecar'}
$incoming="$Cases\SelectionReturn\Photos\NKSC_PARAM\$name.nksc"
Copy-Item -LiteralPath $incoming -Destination $packet -Force
try{
    Open-MoveTrial "$dest\$name"
    $recipe=Get-Content "$dest\NefKon Edits\$name.toml" -Raw
    if($recipe -notmatch '(?m)^ev = ([\d.]+)' -or [single]$Matches[1] -ne [single]0.51 -or
        $recipe -notmatch 'rating = 3' -or $recipe -notmatch 'label = 7' -or $recipe -notmatch 'saturation = 0.5'){
        throw 'Unexpected edits after restart'
    }
}finally{Close-Trial}
if((Get-FileHash $packet).Hash -ne (Get-FileHash $incoming).Hash){throw 'Changed incoming packet'}
Write-Result 'PASS moved linked and independent NEFs, skipped protected and occupied, automatic return after restart.'
