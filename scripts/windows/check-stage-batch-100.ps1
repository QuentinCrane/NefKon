#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[string]$WorkRoot=(Join-Path ([IO.Path]::GetTempPath()) 'NefKon-stage-batch-100'))
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$run=[IO.Directory]::CreateDirectory((Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))).FullName
$photos=[IO.Directory]::CreateDirectory((Join-Path $run 'photos')).FullName
$settings=Join-Path $run 'settings';$log=Join-Path $run 'results.txt';$edits=[IO.Directory]::CreateDirectory((Join-Path $photos 'NefKon Edits')).FullName
$seeds=@(Get-ChildItem -LiteralPath (Join-Path $PSScriptRoot '..\..\samples') -Filter '*.NEF' -File | Sort-Object Name)
if($seeds.Count -lt 10){throw 'Need at least 10 actual RAW scenes'}
$seedHashes=@{};foreach($f in $seeds){$seedHashes[$f.FullName]=(Get-FileHash -LiteralPath $f.FullName).Hash}
$records=@()
foreach($i in 1..102){
 $seed=$seeds[($i-1)%$seeds.Count];$name='frame-{0:d3}.NEF' -f $i
 Copy-Item -LiteralPath $seed.FullName -Destination (Join-Path $photos $name)
 $recipe=Join-Path $edits "$name.toml"
 $lines=@('version = 2','[edits]')
 if($i -eq 1){$lines+=@('ev = 0.75','saturation = 0.5','rating = 5','label = 7','turns = 2')}
 else{$lines+=@('ev = -0.5','saturation = -0.25','rating = 2','label = 3','turns = 1')}
 if($i -eq 102){$lines+='protected = true'}
 $lines|Set-Content -LiteralPath $recipe -Encoding ascii
 $records+=[pscustomobject]@{index=$i;name=$name;seed=$seed.Name;original_sha256=$seedHashes[$seed.FullName];recipe_sha256=(Get-FileHash -LiteralPath $recipe).Hash}
}
$records|Export-Csv -NoTypeInformation -LiteralPath "$run\inputs.csv"
$raw=Join-Path $photos 'frame-001.NEF'
function Check-Grade($ev){
 foreach($r in $records){
  $recipe=Join-Path $edits "$($r.name).toml"
  if($r.index -in 1,102){if((Get-FileHash -LiteralPath $recipe).Hash-ne$r.recipe_sha256){throw "Protected or source recipe changed: $($r.name)"};continue}
  $lines=Get-Content -LiteralPath $recipe
  foreach($field in "ev = $ev",'saturation = -0.25','turns = 1','label = 3','rating = 2'){if($lines -notcontains $field){throw "$($r.name) missing $field"}}
 }
}
function Wait-Grade($ev){
 $deadline=(Get-Date).AddSeconds(45)
 do{try{Check-Grade $ev;return}catch{$last=$_.Exception.Message};Start-Sleep -Milliseconds 500}while((Get-Date)-lt$deadline)
 throw "Batch recipes did not settle: $last"
}
function Select-ExposureOnly {
 Invoke-Control '清空参数'
 $exp=@(Get-Controls|Where-Object {$_.Current.Name-eq'曝光补偿'-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.CheckBox'})[0]
 if(!$exp){throw 'No exposure field selector'}
 $exp.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Toggle()
 Start-Sleep -Milliseconds 400
}
function Open-Run {
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --engine=rust --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
 Wait-ForControl 'RAW 显影*'
}
try {
 Open-Run
 if(Find-Control '独立保存，手动同步'){Invoke-Control '独立保存，手动同步'}
 Invoke-Control '调整(A)';Invoke-Control '设为调色样片'
 Invoke-Control '编辑(E)'
 Invoke-Control '全选 Ctrl+A'
 if(!(Find-Control '批量调色…')){Invoke-Control '调整(A)'};Invoke-Control '批量调色…'
 Wait-ForControl '套用到 100 张'
 Select-ExposureOnly
 $sw=[Diagnostics.Stopwatch]::StartNew();Invoke-Control '套用到 100 张';Wait-Grade 0.75;$sw.Stop()
 Write-Result "PASS selected field on 100 targets; source, protected, other fields untouched, verified in $($sw.Elapsed.TotalSeconds) s"
 if(!(Find-Control '批量调色…')){Invoke-Control '调整(A)'};Invoke-Control '批量调色…';Invoke-Control '撤销上次批量调色';Wait-Grade -0.5
 Write-Result 'PASS undo all 100 target records.'
 if(!(Find-Control '批量调色…')){Invoke-Control '调整(A)'};Invoke-Control '批量调色…';Wait-ForControl '套用到 100 张';Select-ExposureOnly;Invoke-Control '套用到 100 张';Wait-Grade 0.75
}finally{Close-Trial}
try{
 Open-Run;Wait-Grade 0.75
 Write-Result 'PASS 100 edited recipes persisted after restart.'
 Invoke-Control '导出';Invoke-Control '导出当前筛选全部';Invoke-Control '流水号';Invoke-Control '限制长边'
 Wait-ForControl '共 102 张*0001.jpg*'
 $sw=[Diagnostics.Stopwatch]::StartNew();Invoke-Control '开始高级导出';$out=Join-Path $photos 'NefKon Exports'
 $deadline=(Get-Date).AddMinutes(12)
 do{
  if($proc.HasExited){throw 'App exited during export'}
  $count=@(Get-ChildItem -LiteralPath $out -File -Filter '*.jpg' -ErrorAction SilentlyContinue).Count
  if($count -eq 102){break};Start-Sleep -Milliseconds 1000
 }while((Get-Date)-lt$deadline)
 if($count -ne 102){throw "Expected 102 outputs, got $count"}
 Wait-ForControl '高级导出完成：102 张，失败 0 张*'
 $sw.Stop()
 $items=@()
 foreach($i in 1..102){
  $dest=Join-Path $out ('{0:d4}.jpg'-f$i)
  $image=[Drawing.Image]::FromFile($dest)
  try{if([Math]::Max($image.Width,$image.Height)-ne 2000){throw "Unexpected long side: $dest"};$items+=[pscustomobject]@{name=(Split-Path $dest -Leaf);width=$image.Width;height=$image.Height;sha256=(Get-FileHash -LiteralPath $dest).Hash;bytes=(Get-Item -LiteralPath $dest).Length}}finally{$image.Dispose()}
 }
 $items|Export-Csv -NoTypeInformation -LiteralPath "$run\exports.csv"
 if(Test-Path -LiteralPath (Join-Path $settings 'pending-export.toml')){throw 'Successful queue remains pending'}
 Write-Result "PASS 102 real RAW JPEG exports (exact names and dimensions), $($sw.Elapsed.TotalSeconds) s."
 Wait-Grade 0.75
}finally{Close-Trial}
foreach($r in $records){if((Get-FileHash -LiteralPath (Join-Path $photos $r.name)).Hash -ne $r.original_sha256){throw "Source copy changed: $($r.name)"}}
foreach($f in $seeds){if((Get-FileHash -LiteralPath $f.FullName).Hash -ne $seedHashes[$f.FullName]){throw "Original changed: $($f.Name)"}}
Write-Result "PASS SHA-256 of all 102 inputs and $($seeds.Count) original project samples unchanged. Evidence: $run"