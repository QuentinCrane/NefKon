#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][string]$ExePath,
      [Parameter(Mandatory)][string]$RawPath,
      [Parameter(Mandatory)][string]$EvidencePath,
      [switch]$AllowPhysicalInput)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. (Join-Path $PSScriptRoot 'reference-ui-helpers.ps1')
if(!('NefKonLocalInput' -as [type])){
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class NefKonLocalInput {
 [StructLayout(LayoutKind.Sequential)] struct Point {public int X,Y;}
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint msg,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point p);
 [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h,uint flag);
 [DllImport("user32.dll")] static extern void mouse_event(uint f,uint x,uint y,int data,IntPtr extra);
 static bool held=false;
 static void Owner(IntPtr h,int pid){uint owner;if(h==IntPtr.Zero||GetWindowThreadProcessId(h,out owner)==0||owner!=pid)throw new Exception("isolated window ownership changed");}
 public static void Escape(IntPtr h,int pid){Owner(h,pid);if(!PostMessage(h,0x100,(IntPtr)0x1b,(IntPtr)0x10001)||!PostMessage(h,0x101,(IntPtr)0x1b,new IntPtr(unchecked((int)0xc0010001))))throw new Exception("Escape failed");}
 public static void Move(IntPtr h,int pid,int x,int y){Owner(h,pid);if(GetForegroundWindow()!=h)throw new Exception("isolated window lost foreground");var at=WindowFromPoint(new Point{X=x,Y=y});if(at!=h&&GetAncestor(at,2)!=h)throw new Exception("test point is covered by another window");if(!SetCursorPos(x,y))throw new Exception("cursor move failed");}
 public static void Button(IntPtr h,int pid,int x,int y,bool down){Move(h,pid,x,y);mouse_event(down?2u:4u,0,0,0,IntPtr.Zero);held=down;}
 public static void Release(){if(held){mouse_event(4,0,0,0,IntPtr.Zero);held=false;}}
}
'@
}
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$src=(Resolve-Path -LiteralPath $RawPath).Path
$dir=(New-Item -ItemType Directory (Join-Path (New-Item -ItemType Directory -Force $EvidencePath).FullName ('local-'+[guid]::NewGuid().ToString('N')))).FullName
$raw=Join-Path $dir (Split-Path $src -Leaf)
$settings=Join-Path $dir 'settings'
$recipe=Join-Path (Join-Path $dir 'NefKon Edits') ((Split-Path $raw -Leaf)+'.toml')
$log=Join-Path $dir 'local-test.log'
$sha=(Get-FileHash -LiteralPath $src).Hash
Copy-Item -LiteralPath $src -Destination $raw
$script:proc=$null
$prior=[NefKonLocalInput]::GetForegroundWindow()
function Await([scriptblock]$predicate,[string]$failure,[int]$seconds=30){
 $deadline=(Get-Date).AddSeconds($seconds)
 do{if($proc.HasExited){throw 'isolated app exited'};if(& $predicate){return};Start-Sleep -Milliseconds 180}while((Get-Date)-lt$deadline)
 throw $failure
}
function RecipeState{
 if(!(Test-Path -LiteralPath $recipe)){return $null}
 $result=& python -c 'import tomllib,sys,json; d=tomllib.load(open(sys.argv[1],"rb"))["edits"]; print(json.dumps({"bits":d.get("disabled_groups",0),"patches":d.get("patches",[])}))' $recipe 2>$null
 if($LASTEXITCODE -eq 0 -and $result){return ($result|ConvertFrom-Json)}
}
function Expect-Bit([bool]$disabled){
 Await { $v=RecipeState; $null-ne$v-and((($v.bits-band32)-ne0)-eq$disabled) } "Local group did not persist disabled=$disabled"
}
function Expect-Target([double[]]$target){
 Await {$v=RecipeState; $null-ne$v-and$v.patches.Count-gt0-and [Math]::Abs([double]$v.patches[0].target[0]-$target[0])-lt0.0001-and [Math]::Abs([double]$v.patches[0].target[1]-$target[1])-lt0.0001} 'Expected patch position not persisted'
}
function Dump($name){@(Get-Controls|ForEach-Object {$_.Current.Name})|Set-Content -LiteralPath (Join-Path $dir "$name.txt") -Encoding utf8}
function Start-App{
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=rust --view=single --ui=studio --adjustments=workshop --settings-dir "'+$settings+'" "'+$raw+'"') -PassThru
 Wait-ForControl 'RAW 显影*'
 if(!(Find-Control '搜索工具') -and !(Find-Control '搜索调整工具')){Invoke-Control '折叠或展开调整栏'}
 if(!(Find-Control '搜索调整工具')){Invoke-Control '搜索工具'}
 Wait-ForControl '搜索调整工具'
 $search=Find-Control '搜索调整工具'; $search.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue('润饰')
 Wait-ForControl '启用独立局部调整'
}
try{
 Start-App
 Invoke-Control '启用独立局部调整'; Expect-Bit $true
 Invoke-Control '添加独立补丁'; Expect-Bit $false; Wait-ForControl '补丁 1'
 $state=RecipeState
 if(@($state.patches|Where-Object active).Count-ne1){throw 'Expected one active clone'}
 Write-Result 'PASS disabled local group -> panel clone -> enabled group and persisted first patch.'
 Dump 'first-patch'
 Start-Sleep -Milliseconds 600
 $before=(Get-FileHash -LiteralPath $recipe).Hash
 Invoke-Control '在图片中添加克隆补丁'; Wait-ForControl '结束工具 (Esc)'
 Invoke-Control '结束工具 (Esc)'; Await { !(Find-Control '结束工具 (Esc)') } 'Explicit exit did not clear canvas tool'
 if((Get-FileHash -LiteralPath $recipe).Hash-ne$before){throw 'Ending tool changed the recipe'}
 Write-Result 'PASS explicit tool exit is non-destructive.'
 Invoke-Control '在图片中添加克隆补丁'; Wait-ForControl '结束工具 (Esc)'
 $window=[NefKonTrialWindow]::Find($proc)
 [NefKonLocalInput]::Escape($window,$proc.Id)
 Await { !(Find-Control '结束工具 (Esc)') } 'Targeted Escape not received; physical keyboard acceptance required' 5
 if((Get-FileHash -LiteralPath $recipe).Hash-ne$before){throw 'Escape changed the recipe'}
 Write-Result 'PASS isolated Escape exits the canvas tool without changing the recipe.'
 if(!$AllowPhysicalInput){
  Invoke-Control '撤销'
  Await {$v=RecipeState; $null-ne$v -and @($v.patches|Where-Object active).Count-eq0} 'Undo did not remove the first clone'
  Invoke-Control '重做'
  Expect-Bit $false
  Await {$v=RecipeState; $null-ne$v -and @($v.patches|Where-Object active).Count-eq1} 'Redo did not restore the clone'
  Write-Result 'PASS actual UI undo/redo of first clone creation, no physical input.'
 }
 if($AllowPhysicalInput){
  # A fresh fit image's source-space center is the canvas center. The default
  # clone target is (0.5,0.5). No assumptions about the photo aspect ratio.
  Wait-ForControl '照片画布，点击切换原尺寸'
  $box=(Find-Control '照片画布，点击切换原尺寸').Current.BoundingRectangle
  if($box.Width-lt160-or$box.Height-lt120){throw 'canvas too small for guarded drag'}
  $x=[int]($box.Left+$box.Width/2);$y=[int]($box.Top+$box.Height/2)
  $old=[double[]](RecipeState).patches[0].target
  if([Math]::Abs($old[0]-.5)-gt.0001-or[Math]::Abs($old[1]-.5)-gt.0001){throw 'Initial clone target not centered'}
  Invoke-Control '在图片中添加克隆补丁'; Wait-ForControl '结束工具 (Esc)'
  if(![NefKonLocalInput]::SetForegroundWindow($window)){throw 'Cannot focus isolated test window'}
  Start-Sleep -Milliseconds 500
  $hash=(Get-FileHash -LiteralPath $recipe).Hash
  [NefKonLocalInput]::Button($window,$proc.Id,$x,$y,$true)
  Start-Sleep -Milliseconds 130
  foreach($dx in 14,28,42){[NefKonLocalInput]::Move($window,$proc.Id,$x+$dx,$y+10);Start-Sleep -Milliseconds 140}
  Start-Sleep -Milliseconds 600
  if((Get-FileHash -LiteralPath $recipe).Hash-ne$hash){throw 'Drag changed recipe before pointer release'}
  [NefKonLocalInput]::Button($window,$proc.Id,$x+42,$y+10,$false)
  Await {$s=RecipeState; $null-ne$s-and [Math]::Abs([double]$s.patches[0].target[0]-$old[0])-gt.002} 'Drag did not persist a changed target'
  $moved=[double[]](RecipeState).patches[0].target
  if(@((RecipeState).patches|Where-Object active).Count-ne1){throw 'Drag added another patch'}
  Invoke-Control '结束工具 (Esc)'
  Invoke-Control '撤销'; Expect-Target $old
  Invoke-Control '重做'; Expect-Target $moved
  Write-Result "PASS actual drag saved only on release, single undo/redo restored $($old -join ',') -> $($moved -join ',')"
  Dump 'drag-redo'
  Close-Trial
  Start-App
  Wait-ForControl '补丁 1'; Expect-Target $moved
  # The control exists from the reopened recipe; verify the loaded numeric UI where supported.
  $target=@(Get-Controls|Where-Object {$_.Current.Name-eq'克隆目标 X' -and $_.Current.ControlType.ProgrammaticName-eq'ControlType.Slider'})|Select-Object -First 1
  $range=$null
  if($target -and $target.TryGetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern,[ref]$range)){
   if([Math]::Abs($range.Current.Value-$moved[0]*100)-gt1.1){throw 'Reopened slider value differs from persisted target'}
  }else{Write-Result 'Reopened patch UI verified; numeric UIA range not exposed by this control.'}
  Write-Result 'PASS reopening restored the single edited clone and saved target.'
 }else{
  Write-Result 'SKIPPED physical mouse drag and its undo/redo; creation and reopen/export covered without physical input.'
 }
 foreach($i in 2..8){Invoke-Control '添加独立补丁';Wait-ForControl "补丁 $i"}
 Await {$s=RecipeState;$null-ne$s-and @($s.patches|Where-Object active).Count-eq8} 'Eight patches not persisted'
 Start-Sleep -Milliseconds 700
 $before=(Get-FileHash -LiteralPath $recipe).Hash
 Invoke-Control '添加独立补丁'; Wait-ForControl '*最多八个独立克隆补丁*'
 if((Get-FileHash -LiteralPath $recipe).Hash-ne$before){throw 'A ninth patch changed the recipe'}
 Expect-Bit $false
 Write-Result 'PASS eight-patch limit reports feedback without changing recipe.'
 Dump 'eight-patches'
 Close-Trial
 Start-App
 Wait-ForControl '补丁 8'
 Await {$v=RecipeState; $null-ne$v -and @($v.patches|Where-Object active).Count-eq8} 'Reopen lost patches'
 if((Get-FileHash -LiteralPath $recipe).Hash-ne$before){throw 'Opening the saved recipe changed its bytes'}
 Write-Result 'PASS all eight clone patches load after app restart without rewriting recipe.'
 Invoke-Control '导出'
 Wait-ForControl '输出色彩空间'
 $format=@(Get-Controls|Where-Object {$_.Current.Name-eq'TIFF 16 位'})[-1]
 $p=$null
 if($format.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$p)){$p.Select()}else{$format.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()}
 Wait-ForControl 'LZW 压缩'
 Invoke-Control 'Display P3'
 Invoke-Control '开始高级导出'
 Wait-ForControl '高级导出完成：1 张，失败 0 张*'
 Close-Trial
 $lab=Join-Path (Split-Path $exe) 'nefkon-lab.exe'
 $render=Join-Path $dir 'render-current.tif';$untouched=Join-Path $dir 'render-default.tif';$icc=Join-Path $dir 'p3.icc'
 & $lab render-recipe $raw $render
 if($LASTEXITCODE){throw 'Failed to render saved local edit'}
 & $lab render-with rust $raw 0 $untouched
 if($LASTEXITCODE){throw 'Failed baseline without local edits'}
 $diag=(& $lab diagnose $untouched $render|Out-String)
 if($LASTEXITCODE -or $diag -notmatch 'mae:\s*(?:[1-9][0-9]*(?:\.[0-9]+)?|0\.[0-9]*[1-9][0-9]*)'){throw "Local edit did not produce verified image changes: $diag"}
 $diag|Set-Content -LiteralPath (Join-Path $dir 'local-pixel-difference.txt') -Encoding utf8
 & $lab builtin-icc p3 $icc
 if($LASTEXITCODE){throw 'Profile generation failed'}
 $dest=Join-Path $dir ('NefKon Exports\'+[IO.Path]::GetFileNameWithoutExtension($raw)+'_export.tif')
 & $lab verify-icc $render $icc $dest | Tee-Object -FilePath $log -Append
 if($LASTEXITCODE){throw 'Exported local-edit pixels or embedded profile differ'}
 Write-Result 'PASS reopened local recipe actually exported full-size RGB16 Display P3 with pixel-exact conversion from independent rendered recipe.'
 if((Get-FileHash -LiteralPath $raw).Hash-ne$sha -or (Get-FileHash -LiteralPath $src).Hash-ne$sha){throw 'original photo changed'}
 if($AllowPhysicalInput){Write-Result 'ALL_LOCAL_TOOLS_UIA_AND_PHYSICAL_PASS'}
 else{Write-Result 'ALL_LOCAL_TOOLS_UIA_PASS'}
}finally{
 if($AllowPhysicalInput){[NefKonLocalInput]::Release()}
 try{Close-Trial}catch{Write-Warning $_;if($proc-and !$proc.HasExited){Stop-Process -Id $proc.Id}}
 if($AllowPhysicalInput-and$prior-ne0){[void][NefKonLocalInput]::SetForegroundWindow($prior)}
 Write-Host "Evidence: $dir"
}
