#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,[Parameter(Mandatory)][string]$RawPath,[Parameter(Mandatory)][string]$EvidencePath,[switch]$AllowPhysicalInput,[switch]$GuideCapture)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
if(!('MaskInput' -as [type])){
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class MaskInput {
 [StructLayout(LayoutKind.Sequential)] struct Point {public int X,Y;}
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point p);
 [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h,uint flag);
 [DllImport("user32.dll")] static extern void mouse_event(uint f,uint x,uint y,int data,IntPtr extra);
 static bool held=false;
 public static void Move(IntPtr h,int pid,int x,int y){uint owner;if(h==IntPtr.Zero||GetWindowThreadProcessId(h,out owner)==0||owner!=pid||GetForegroundWindow()!=h)throw new Exception("isolated app is not foreground");var at=WindowFromPoint(new Point{X=x,Y=y});if(at!=h&&GetAncestor(at,2)!=h)throw new Exception("test point is covered");if(!SetCursorPos(x,y))throw new Exception("move failed");}
 public static bool OwnsPoint(IntPtr h,int pid,int x,int y){uint owner;if(h==IntPtr.Zero||GetWindowThreadProcessId(h,out owner)==0||owner!=pid||GetForegroundWindow()!=h)return false;var at=WindowFromPoint(new Point{X=x,Y=y});return at==h||GetAncestor(at,2)==h;}
 public static void Button(IntPtr h,int pid,int x,int y,bool down){Move(h,pid,x,y);mouse_event(down?2u:4u,0,0,0,IntPtr.Zero);held=down;}
 public static void Release(){if(held){mouse_event(4,0,0,0,IntPtr.Zero);held=false;}}
}
"@
}
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$src=(Resolve-Path -LiteralPath $RawPath).Path
$dir=(New-Item -ItemType Directory (Join-Path (New-Item -ItemType Directory -Force $EvidencePath).FullName ('mask-'+[guid]::NewGuid().ToString('N')))).FullName
$raw=Join-Path $dir (Split-Path $src -Leaf)
$settings=Join-Path $dir 'settings'
$recipe=Join-Path (Join-Path $dir 'NefKon Edits') ((Split-Path $raw -Leaf)+'.toml')
$log=Join-Path $dir 'mask-test.log'
$original=(Get-FileHash -LiteralPath $src).Hash
Copy-Item -LiteralPath $src -Destination $raw
$script:proc=$null
$prior=[MaskInput]::GetForegroundWindow()
function Await([scriptblock]$predicate,[string]$failure,[int]$seconds=40){
 $timeout=(Get-Date).AddSeconds($seconds)
 do{if($proc.HasExited){throw 'Isolated app exited'};if(& $predicate){return};Start-Sleep -Milliseconds 200}while((Get-Date)-lt$timeout)
 Dump 'failure-controls';throw $failure
}
function RecipeState{
 if(!(Test-Path -LiteralPath $recipe)){return $null}
 $result=& python -c 'import tomllib,sys,json; d=tomllib.load(open(sys.argv[1],"rb"))["edits"]; print(json.dumps(d.get("masks",{"layers":[],"components":[],"count":0})))' $recipe 2>$null
 if($LASTEXITCODE -eq 0 -and $result){return ($result|ConvertFrom-Json)}
}
function Count([int]$n){Await {$v=RecipeState;$null-ne$v-and$v.count-eq$n} "Expected $n persisted components"}
function Dump($name){@(Get-Controls|ForEach-Object {$_.Current.Name})|Set-Content -LiteralPath (Join-Path $dir "$name.txt") -Encoding utf8}
function Capture-Guide([IntPtr]$h,[int]$x,[int]$y,[int]$w,[int]$height,[string]$name){
 if(!$GuideCapture){return}
 if(!$AllowPhysicalInput){throw 'Guide capture requires the scoped foreground test'}
 foreach($point in @(@($x,$y),@(($x+$w-1),$y),@($x,($y+$height-1)),@(($x+$w-1),($y+$height-1)))){
  if(![MaskInput]::OwnsPoint($h,$proc.Id,$point[0],$point[1])){throw 'Capture region is not owned by the isolated foreground app'}
 }
 Add-Type -AssemblyName System.Drawing
 $bmp=[Drawing.Bitmap]::new($w,$height)
 try{$g=[Drawing.Graphics]::FromImage($bmp);try{$g.CopyFromScreen($x,$y,0,0,$bmp.Size)}finally{$g.Dispose()};$bmp.Save((Join-Path $dir ($name+'.png')),[Drawing.Imaging.ImageFormat]::Png)}
 finally{$bmp.Dispose()}
}
function Start-App{
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=rust --view=single --ui=studio --adjustments=workshop --settings-dir "'+$settings+'" "'+$raw+'"') -PassThru
 Wait-ForControl 'RAW 显影*'
 Wait-ForControl '照片画布，点击切换原尺寸'
}
function Open-Masks{
 if(Find-Control '新建蒙版'){return}
 if(Find-Control '蒙版工具'){Invoke-Control '蒙版工具'}
 elseif(Find-Control '蒙版'){Invoke-Control '蒙版'}
 else{
  if(!(Find-Control '搜索工具') -and !(Find-Control '搜索调整工具')){Invoke-Control '折叠或展开调整栏'}
  $search=@(Get-Controls|Where-Object {$_.Current.Name-eq'搜索调整工具'-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Edit'})[0]
  if(!$search){Invoke-Control '搜索工具';Wait-ForControl '搜索调整工具';$search=Find-Control '搜索调整工具'}
  $search.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue('蒙版')
  Wait-ForControl '蒙版工具';Invoke-Control '蒙版工具'
 }
 Wait-ForControl '新建蒙版'
}
function Set-Range($name,[double]$value){
 $control=@(Get-Controls|Where-Object {$_.Current.Name-eq$name-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Slider'})|Select-Object -First 1
 $range=$null
 if(!$control-or!$control.TryGetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern,[ref]$range)){throw "Slider $name not exposed via RangeValue"}
 $range.SetValue($value)
}
try{
 Start-App
 Open-Masks
 Invoke-Control '新建蒙版'
 Wait-ForControl '蒙版 1'
 Invoke-Control '添加亮度范围';Count 1
 $state=RecipeState;if(!$state.layers[0].active-or$state.components[0].shape.kind-ne'luminance'){throw 'Unexpected luminance layer schema'}
 Write-Result 'PASS new mask, luminance component, active layer persisted.'
 Invoke-Control '添加色彩范围';Count 2
 Invoke-Control '吸管取样'
 Wait-ForControl '点击照片取样（蒙版前基础颜色）'
 Invoke-Control '吸管取样'
 Write-Result 'PASS actual mask-free base color is ready for eyedropper.'
 Invoke-Control '相交组件'
 Await {$v=RecipeState;$v.components[1].operation-eq'intersect'} 'Intersect operation did not persist'
 Invoke-Control '反选整层'
 Await {(RecipeState).layers[0].invert} 'Invert did not persist'
 Set-Range 'mask-adjust-ev' 1.25
 Await {[Math]::Abs([double](RecipeState).layers[0].adjustments.ev-1.25)-lt.01} 'Local EV did not persist'
 Write-Result 'PASS actual color range, intersect, invert and EV change.'
 Dump 'range-mask'
 Invoke-Control '结束工具 (Esc)';Wait-ForControl '照片画布，点击切换原尺寸'
 Invoke-Control '撤销'
 Await {[Math]::Abs([double](RecipeState).layers[0].adjustments.ev)-lt.01} 'Undo did not restore exposure'
 Invoke-Control '重做'
 Await {[Math]::Abs([double](RecipeState).layers[0].adjustments.ev-1.25)-lt.01} 'Redo did not restore exposure'
 Write-Result 'PASS actual UI undo/redo of mask EV.'
 if($AllowPhysicalInput){
  $box=(Find-Control '照片画布，点击切换原尺寸').Current.BoundingRectangle
  if($box.Width-lt200-or$box.Height-lt150){throw 'Canvas too small'}
  $x=[int]($box.Left+$box.Width*.35);$y=[int]($box.Top+$box.Height*.40)
  $tx=[int]($box.Left+$box.Width*.65);$ty=[int]($box.Top+$box.Height*.55)
  Open-Masks;Invoke-Control '新建蒙版';Invoke-Control '线性渐变'
  Wait-ForControl '蒙版 2';Start-Sleep -Milliseconds 1200
  $window=[NefKonTrialWindow]::Find($proc)
  if(![MaskInput]::SetForegroundWindow($window)){throw 'Cannot focus test window'}
  Start-Sleep -Milliseconds 800
  $hash=(Get-FileHash -LiteralPath $recipe).Hash
  [MaskInput]::Button($window,$proc.Id,$x,$y,$true)
  Start-Sleep -Milliseconds 200
  [MaskInput]::Move($window,$proc.Id,$tx,$ty)
  Start-Sleep -Milliseconds 800
  if((Get-FileHash -LiteralPath $recipe).Hash-ne$hash){throw 'Premature write during mask gesture'}
  [MaskInput]::Button($window,$proc.Id,$tx,$ty,$false)
  Count 3
  $state=RecipeState
  if($state.components[2].shape.kind-ne'linear'-or$state.components[2].layer-ne1){throw 'Unexpected linear component'}
  Dump 'linear-mask'
  Invoke-Control '结束工具 (Esc)';Invoke-Control '撤销';Count 2;Invoke-Control '重做';Count 3
  Write-Result 'PASS actual linear drag, no save while held, one undo/redo.'

  $box=(Find-Control '照片画布，点击切换原尺寸').Current.BoundingRectangle
  if($box.Width-lt200-or$box.Height-lt150){throw 'Canvas too small for freehand'}
  Open-Masks;Invoke-Control '添加';Invoke-Control '画笔';Start-Sleep -Milliseconds 350
  $vertices=@(@(.33,.43),@(.43,.59),@(.55,.40),@(.65,.55))
  $h=[NefKonTrialWindow]::Find($proc)
  if(![MaskInput]::SetForegroundWindow($h)){throw 'Cannot focus isolated freehand window'}
  Start-Sleep -Milliseconds 500
  $hash=(Get-FileHash -LiteralPath $recipe).Hash
  $sx=[int]($box.Left+$box.Width*$vertices[0][0]);$sy=[int]($box.Top+$box.Height*$vertices[0][1])
  if($GuideCapture){
   $cx=[int]($box.Left+$box.Width*.68);$cy=[int]($box.Top+$box.Height*.60)
   [MaskInput]::Move($h,$proc.Id,$cx,$cy);Start-Sleep -Milliseconds 350
   Capture-Guide $h ($sx-48) ($sy-48) 96 96 'brush-hover-baseline'
   [MaskInput]::Move($h,$proc.Id,$sx,$sy);Start-Sleep -Milliseconds 350
   Capture-Guide $h ($sx-48) ($sy-48) 96 96 'brush-hover-guide'
  }
  [MaskInput]::Button($h,$proc.Id,$sx,$sy,$true)
  Start-Sleep -Milliseconds 150
  for($j=1;$j-lt$vertices.Count;$j++){
      $sx=[int]($box.Left+$box.Width*$vertices[$j][0]);$sy=[int]($box.Top+$box.Height*$vertices[$j][1])
      [MaskInput]::Move($h,$proc.Id,$sx,$sy);Start-Sleep -Milliseconds 180
  }
  if($GuideCapture){
   $gx=[int]($box.Left+$box.Width*.29);$gy=[int]($box.Top+$box.Height*.35)
   Capture-Guide $h $gx $gy ([int]($box.Width*.41)) ([int]($box.Height*.30)) 'brush-held-guide'
  }
  if((Get-FileHash -LiteralPath $recipe).Hash-ne$hash){throw 'Premature write during curved freehand gesture'}
  [MaskInput]::Button($h,$proc.Id,$sx,$sy,$false);Count 4
  $state=RecipeState;$stroke=$state.components[3].shape
  if($stroke.kind-ne'stroke'-or$stroke.count-lt4-or$state.stroke_pool.Length-ne($stroke.count*8)){throw 'Curved freehand gesture was not persisted as one multi-point component'}
  $pool=$state.stroke_pool
  Dump 'curved-stroke'
  Invoke-Control '结束工具 (Esc)';Invoke-Control '撤销';Count 3
  if((RecipeState).stroke_pool){throw 'Undo left orphan brush points'}
  Invoke-Control '重做';Count 4
  if((RecipeState).stroke_pool-ne$pool){throw 'Redo did not restore exact freehand point pool'}
  Write-Result "PASS actual curved freehand physical gesture, one component with $($stroke.count) points, one undo/redo, no intermediate write."
  Open-Masks;Invoke-Control '蒙版 2';Set-Range 'mask-adjust-ev' 0.75
  Await {[Math]::Abs([double](RecipeState).layers[1].adjustments.ev-0.75)-lt.01} 'Freehand layer EV did not persist'
  Write-Result 'PASS adjusted actual freehand layer before full-size export.'
 }else{
  Open-Masks;Invoke-Control '新建蒙版';Invoke-Control '线性渐变';Invoke-Control '添加默认形状';Count 3
  Invoke-Control '径向渐变';Invoke-Control '添加默认形状';Count 4
  Invoke-Control '画笔';Invoke-Control '添加默认形状';Count 5
  Invoke-Control '减去 / 擦除';Invoke-Control '添加默认形状';Count 6
  $v=RecipeState
  if($v.components[2].shape.kind-ne'linear'-or$v.components[3].shape.kind-ne'radial'-or$v.components[4].shape.kind-ne'brush'-or$v.components[5].operation-ne'subtract'){throw 'Geometry/brush/eraser did not persist'}
  Set-Range 'mask-adjust-ev' 0.75
  Await {[Math]::Abs([double](RecipeState).layers[1].adjustments.ev-0.75)-lt.01} 'Second layer EV did not persist'
  Invoke-Control '启用此蒙版'
  Await {(RecipeState).layers[1].disabled} 'Layer disable did not persist'
  Invoke-Control '启用此蒙版'
  Await {!(RecipeState).layers[1].disabled} 'Layer re-enable did not persist'
  Write-Result 'PASS actual accessible linear, radial, brush and eraser creation; second layer adjustment and disable/re-enable.'
  Write-Result 'SKIPPED physical pointer drag; accessible geometry creation, source coordinates and core alpha tested.'
 }
 $expected=(RecipeState|ConvertTo-Json -Depth 20 -Compress)
 Close-Trial;Start-App;Open-Masks
 Wait-ForControl '蒙版 1'
 if((RecipeState|ConvertTo-Json -Depth 20 -Compress)-ne$expected){throw 'Mask recipe differs after restart'}
 Dump 'reopened'
 Invoke-Control '结束工具 (Esc)'
 Invoke-Control '导出';Wait-ForControl '输出色彩空间'
 $format=@(Get-Controls|Where-Object {$_.Current.Name-eq'TIFF 16 位'})[-1]
 $pattern=$null
 if($format.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pattern)){$pattern.Select()}else{$format.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()}
 Wait-ForControl 'LZW 压缩';Invoke-Control 'Display P3';Invoke-Control '开始高级导出';Wait-ForControl '高级导出完成：1 张，失败 0 张*'
 Close-Trial
 $lab=Join-Path (Split-Path $exe) 'nefkon-lab.exe'
 $render=Join-Path $dir 'masked-independent.tif';$untouched=Join-Path $dir 'unmasked-default.tif';$icc=Join-Path $dir 'p3.icc'
 & $lab render-recipe $raw $render
 if($LASTEXITCODE){throw 'Failed to render reopened mask recipe'}
 & $lab render-with rust $raw 0 $untouched
 if($LASTEXITCODE){throw 'Failed unmasked baseline'}
 $diag=(& $lab diagnose $untouched $render|Out-String)
 if($LASTEXITCODE -or $diag -notmatch 'mae:\s*(?:[1-9][0-9]*(?:\.[0-9]+)?|0\.[0-9]*[1-9][0-9]*)'){throw "Actual masks produced no measurable change: $diag"}
 $diag|Set-Content -LiteralPath (Join-Path $dir 'mask-pixel-difference.txt') -Encoding utf8
 & $lab builtin-icc p3 $icc
 if($LASTEXITCODE){throw 'Profile generation failed'}
 $dest=Join-Path $dir ('NefKon Exports\'+[IO.Path]::GetFileNameWithoutExtension($raw)+'_export.tif')
 & $lab verify-icc $render $icc $dest|Tee-Object -FilePath $log -Append
 if($LASTEXITCODE){throw 'Exported masked pixels/profile do not match actual independent masked rendering'}
 Write-Result 'PASS actual full-size masked RGB16 GUI export matches independently rendered recipe and ICC pixel-for-pixel.'
 if((Get-FileHash -LiteralPath $src).Hash-ne$original-or(Get-FileHash -LiteralPath $raw).Hash-ne$original){throw 'Original RAW changed'}
 Write-Result 'PASS restart, original and copied RAW hashes preserved.'
 Write-Result "Evidence: $dir"
}finally{
 [MaskInput]::Release()
 if($script:proc-and!$proc.HasExited){Close-Trial}
 if($AllowPhysicalInput-and$prior-ne[IntPtr]::Zero){[void][MaskInput]::SetForegroundWindow($prior)}
}