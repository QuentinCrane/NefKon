#Requires -Version 7.2
[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$ExePath,
 [Parameter(Mandatory)][string]$RawPersonPath,
 [Parameter(Mandatory)][string]$LandscapePath,
 [Parameter(Mandatory)][string]$EvidencePath,
 [string]$ModelPath=$env:NEFKON_SMART_MASK_MODEL,
 [ValidateSet('CPU','CUDA')][string]$Backend='CPU',
 [string]$LabPath,
 [string]$PythonPath='python'
)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
$exe=(Resolve-Path -LiteralPath $ExePath).Path
if(!$LabPath){$LabPath=Join-Path (Split-Path $exe) 'nefkon-lab.exe'}
$lab=(Resolve-Path -LiteralPath $LabPath).Path
if($ModelPath){$ModelPath=(Resolve-Path -LiteralPath $ModelPath).Path}
$dir=(New-Item -ItemType Directory (Join-Path (New-Item -ItemType Directory -Force $EvidencePath).FullName ('smart-mask-'+[guid]::NewGuid().ToString('N')))).FullName
$log=Join-Path $dir 'smart-mask-test.log'
$script:proc=$null
$invalid=Join-Path $dir 'invalid-local-model.onnx'
[IO.File]::WriteAllBytes($invalid,[byte[]]@(0,1,2,3))
function Dump([string]$name){
 @(Get-Controls|ForEach-Object {"$($_.Current.Name) | $($_.Current.ControlType.ProgrammaticName) | enabled=$($_.Current.IsEnabled)"})|Set-Content -LiteralPath (Join-Path $dir "$name.txt") -Encoding utf8
}
function Await([scriptblock]$predicate,[string]$failure,[int]$seconds=120){
 $until=(Get-Date).AddSeconds($seconds)
 do{if($proc.HasExited){throw 'Isolated app exited'};if(& $predicate){return};Start-Sleep -Milliseconds 150}while((Get-Date)-lt$until)
 Dump 'failure-controls';throw $failure
}
function Set-Photo([string]$source,[string]$folder){
 $script:src=(Resolve-Path -LiteralPath $source).Path
 $script:original=(Get-FileHash -LiteralPath $src).Hash
 $script:case=(New-Item -ItemType Directory (Join-Path $dir $folder)).FullName
 $script:raw=Join-Path $case (Split-Path $src -Leaf)
 Copy-Item -LiteralPath $src -Destination $raw
 $script:settings=Join-Path $case 'settings'
 $script:recipe=Join-Path (Join-Path $case 'NefKon Edits') ((Split-Path $raw -Leaf)+'.toml')
 $script:assets=Join-Path (Join-Path $case 'NefKon Masks') (Split-Path $raw -Leaf)
}
function Start-App([switch]$InvalidModel){
 # Environment override lives in the isolated child only, never the user profile or system.
 $start=[Diagnostics.ProcessStartInfo]::new($exe)
 $start.UseShellExecute=$false
 $start.WorkingDirectory=(Split-Path $exe)
 foreach($a in @('--engine=rust','--view=single','--ui=studio','--adjustments=workshop','--settings-dir',$settings,$raw)){[void]$start.ArgumentList.Add($a)}
 if($InvalidModel){$start.Environment['NEFKON_SMART_MASK_MODEL']=$invalid}
 elseif($ModelPath){$start.Environment['NEFKON_SMART_MASK_MODEL']=$ModelPath}
 $script:proc=[Diagnostics.Process]::Start($start)
 Await {Find-Control 'RAW 显影*'} 'Workspace not available'
 Await {Find-Control '照片画布，点击切换原尺寸'} 'Canvas not available'
}
function State{
 if(!(Test-Path -LiteralPath $recipe)){return $null}
 $out=& $PythonPath -c 'import tomllib,sys,json; d=tomllib.load(open(sys.argv[1],"rb"))["edits"]; print(json.dumps(d.get("masks",{"layers":[],"components":[],"count":0})))' $recipe 2>$null
 if($LASTEXITCODE-eq0-and$out){return ($out|ConvertFrom-Json)}
}
function Count([int]$n){Await {$v=State; ($n-eq0-and$null-eq$v)-or($null-ne$v-and$v.count-eq$n)} "Expected $n persisted components"}
function Open-Masks{
 if(Find-Control 'AI 对象识别'){return}
 if(Find-Control '蒙版工具'){Invoke-Control '蒙版工具'}
 elseif(Find-Control '蒙版'){Invoke-Control '蒙版'}else{
  if(!(Find-Control '搜索工具') -and !(Find-Control '搜索调整工具')){Invoke-Control '折叠或展开调整栏'}
  $search=@(Get-Controls|Where-Object {$_.Current.Name-eq'搜索调整工具'-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Edit'})[0]
  if(!$search){Invoke-Control '搜索工具';Wait-ForControl '搜索调整工具';$search=Find-Control '搜索调整工具'}
  $search.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue('蒙版');Await {Find-Control '蒙版工具'} 'Mask search unavailable';Invoke-Control '蒙版工具'
 }
 Await {Find-Control '识别照片对象'} 'AI smart mask panel unavailable'
}
function Set-Range([string]$name,[double]$value){
 $control=@(Get-Controls|Where-Object {$_.Current.Name-eq$name-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Slider'})|Select-Object -First 1
 $pattern=$null
 if(!$control-or!$control.TryGetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern,[ref]$pattern)){throw "Slider $name not exposed via RangeValue"}
 $pattern.SetValue($value)
}
function Assert-Hashes{
 if((Get-FileHash -LiteralPath $src).Hash-ne$original-or(Get-FileHash -LiteralPath $raw).Hash-ne$original){throw 'Original or copied source changed'}
}
function Asset([int]$index,[string]$expectedLabel){
 $shape=(State).components[$index].shape
 if($shape.kind-ne'raster'-or$shape.content_sha256.Count-ne32){throw 'Expected real raster component'}
 $id=($shape.content_sha256|ForEach-Object {([byte]$_).ToString('x2')})-join''
 $path=Join-Path $assets ($id+'.nkmask')
 if(!(Test-Path -LiteralPath $path)){throw 'Source-bound raster missing'}
 if((Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant()-ne$id){throw 'Raster content address mismatch'}
 $result=& $PythonPath -c 'import hashlib,sys,struct,json; b=open(sys.argv[1],"rb").read(); assert b[:8]==b"NKMSK001"; assert b[8:40].hex()==sys.argv[2].lower(); assert b[40:72].hex()=="f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1"; sw,sh,w,h=struct.unpack_from("<4I",b,72); offset=88; fields=[]; exec("for _ in range(4):\n n=struct.unpack_from(\"<H\",b,offset)[0]\n offset+=2\n fields.append(b[offset:offset+n].decode(\"utf-8\"))\n offset+=n"); a=b[offset:]; assert sw>0 and sh>0 and w>0 and h>0 and len(a)==w*h and min(a)==0 and max(a)>0; print(json.dumps(dict(label=fields[2],source=[sw,sh],size=[w,h],coverage=sum(x>0 for x in a)/len(a)),ensure_ascii=True))' $path $original
 if($LASTEXITCODE){throw 'Raster binary metadata/alpha verification failed'}
 $meta=$result|ConvertFrom-Json
 if($meta.label-ne$expectedLabel){throw "Expected $expectedLabel, got $($meta.label)"}
 $result|Set-Content -LiteralPath (Join-Path $case "$expectedLabel-asset.json") -Encoding utf8
 return $id
}
function Identify([string[]]$candidates){
 Invoke-Control $Backend
 Invoke-Control '识别照片对象'
 foreach($candidate in $candidates){Await {(Find-Control $candidate)-and(Find-Control $candidate).Current.IsEnabled} "Recognition failed to offer $candidate"}
}
function Save-Candidate([string]$label,[int]$expectedCount){
 Invoke-Control $label
 Count $expectedCount
 Await {Find-Control '已添加智能蒙版'} 'Smart mask save did not complete'
 return (Asset ($expectedCount-1) $label)
}
function Export-Compare{
 Invoke-Control '结束工具 (Esc)'
 Invoke-Control '导出';Await {Find-Control '输出色彩空间'} 'Export options unavailable'
 $format=@(Get-Controls|Where-Object {$_.Current.Name-eq'TIFF 16 位'})[-1];$pattern=$null
 if(!$format){throw 'TIFF option unavailable'}
 if($format.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pattern)){$pattern.Select()}else{$format.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()}
 Await {Find-Control 'LZW 压缩'} 'TIFF export settings unavailable';Invoke-Control 'Display P3';Invoke-Control '开始高级导出'
 Await {Find-Control '高级导出完成：1 张，失败 0 张*'} 'Masked TIFF export did not complete' 240
 Close-Trial
 $render=Join-Path $case 'masked-independent.tif';$base=Join-Path $case 'unmasked-default.tif';$icc=Join-Path $case 'p3.icc'
 & $lab render-recipe $raw $render;if($LASTEXITCODE){throw 'Reopened mask recipe did not render'}
 & $lab render-with rust $raw 0 $base;if($LASTEXITCODE){throw 'Unmasked baseline failed'}
 $diag=(& $lab diagnose $base $render|Out-String)
 if($LASTEXITCODE-or$diag-notmatch 'mae:\s*(?:[1-9][0-9]*(?:\.[0-9]+)?|0\.[0-9]*[1-9][0-9]*)'){throw "Masked recipe produced no measurable change: $diag"}
 $diag|Set-Content -LiteralPath (Join-Path $case 'pixel-difference.txt') -Encoding utf8
 & $lab builtin-icc p3 $icc;if($LASTEXITCODE){throw 'ICC creation failed'}
 $dest=Join-Path $case ('NefKon Exports\'+[IO.Path]::GetFileNameWithoutExtension($raw)+'_export.tif')
 & $lab verify-icc $render $icc $dest|Tee-Object -FilePath $log -Append
 if($LASTEXITCODE){throw 'GUI export differs from independent recipe or ICC'}
 Write-Result 'PASS GUI TIFF RGB16 pixels / Display P3 ICC match the independently rendered reopened recipe, with nonzero effect versus untouched.'
}
try{
 Set-Photo $RawPersonPath 'portrait'
 Start-App;Open-Masks;Identify @('所有人物')
 Dump 'portrait-candidates'
 $id=Save-Candidate '所有人物' 1
 Write-Result "PASS RAW recognition and persisted person raster $id"
 Invoke-Control '结束工具 (Esc)';Invoke-Control '撤销';Count 0;Invoke-Control '重做';Count 1
 if((Asset 0 '所有人物')-ne$id){throw 'Redo did not restore raster identity'}
 Open-Masks;Invoke-Control '线性渐变';Invoke-Control '添加默认形状';Count 2
 $v=State
 if($v.components[1].shape.kind-ne'linear'-or$v.components[1].layer-ne$v.components[0].layer){throw 'Manual shape did not combine on raster layer'}
 Invoke-Control '相交组件';Await {(State).components[1].operation-eq'intersect'} 'Manual shape intersection not persisted'
 Set-Range 'mask-adjust-ev' 1.0;Await {[Math]::Abs([double](State).layers[0].adjustments.ev-1.0)-lt.01} 'Local exposure not persisted'
 Invoke-Control '结束工具 (Esc)';Invoke-Control '撤销';Await {[Math]::Abs([double](State).layers[0].adjustments.ev)-lt.01} 'Undo EV failed'
 Invoke-Control '重做';Await {[Math]::Abs([double](State).layers[0].adjustments.ev-1.0)-lt.01} 'Redo EV failed'
 $saved=State|ConvertTo-Json -Depth 20 -Compress
 Close-Trial;Start-App -InvalidModel;Open-Masks
 if((State|ConvertTo-Json -Depth 20 -Compress)-ne$saved-or(Asset 0 '所有人物')-ne$id){throw 'Raster or recipe changed across offline restart'}
 Dump 'portrait-reopened-offline'
 Write-Result 'PASS raster undo/redo, manual linear intersection, local EV undo/redo and persistence with invalid model on restart.'
 Export-Compare;Assert-Hashes
 Set-Photo $LandscapePath 'landscape'
 Start-App;Open-Masks
 # Cancel immediately after UIA invocation; if inference finished before we see the button, explicitly report untested race.
 Invoke-Control $Backend
 $recognize=Find-Control '识别照片对象';$recognize.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
 $deadline=(Get-Date).AddSeconds(5);$seen=$false
 do{$cancel=Find-Control '取消识别 / 保存';if($cancel-and$cancel.Current.IsEnabled){$seen=$true;break};Start-Sleep -Milliseconds 50}while((Get-Date)-lt$deadline)
 if($seen){
  $cancel.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
  Await {Find-Control '已取消智能蒙版任务'} 'Cancel did not return acknowledgement'
  Await {(Find-Control '识别照片对象').Current.IsEnabled} 'Cancel did not re-enable recognition'
  Start-Sleep -Milliseconds 800;Count 0
  if(Test-Path -LiteralPath $assets){if(@(Get-ChildItem -LiteralPath $assets -Filter '*.nkmask').Count){throw 'Cancelled analysis persisted an unselected asset'}}
  Write-Result 'PASS cancellation acknowledgement, no recipe component or selected raster persisted.'
 }else{Write-Result 'SKIPPED cancellation race: no live cancel control observed within window.'}
 Identify @('天空','树木','草地','水域')
 Dump 'landscape-candidates'
 $sky=Save-Candidate '天空' 1
 Set-Range 'mask-adjust-ev' -0.75;Await {[Math]::Abs([double](State).layers[0].adjustments.ev+0.75)-lt.01} 'Sky EV not persisted'
 Invoke-Control '新建蒙版';Await {Find-Control '蒙版 2'} 'Second layer unavailable'
 $water=Save-Candidate '水域' 2
 if($sky-eq$water-or(State).components[1].layer-eq(State).components[0].layer){throw 'Sky and water not independently authored'}
 Set-Range 'mask-adjust-ev' 0.5;Await {[Math]::Abs([double](State).layers[1].adjustments.ev-0.5)-lt.01} 'Water EV not persisted'
 $saved=State|ConvertTo-Json -Depth 20 -Compress
 Close-Trial;Start-App -InvalidModel;Open-Masks
 if((State|ConvertTo-Json -Depth 20 -Compress)-ne$saved-or(Asset 0 '天空')-ne$sky-or(Asset 1 '水域')-ne$water){throw 'Landscape recipe or assets changed on offline restart'}
 Dump 'landscape-reopened-offline'
 Close-Trial;Assert-Hashes
 Write-Result 'PASS landscape sky/tree/grass/water recognition, independent sky and water rasters + EV, offline restart and both original hashes preserved.'
 Write-Result 'NOT TESTED: rapid switch race or physical pointer gestures; this isolated UIA run does not simulate global input.'
 Write-Result "Evidence: $dir"
}finally{if($script:proc-and!$proc.HasExited){Close-Trial}}

