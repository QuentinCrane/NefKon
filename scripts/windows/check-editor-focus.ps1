[CmdletBinding()]
param([string]$Source=(Join-Path $PSScriptRoot '..\..\samples\DSC_4345.NEF'),[string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-editor-focus'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$exe=(Resolve-Path (Join-Path $repo 'target\release\nefkon.exe')).Path
$lab=(Resolve-Path (Join-Path $repo 'target\release\nefkon-lab.exe')).Path
$d=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$raw=Join-Path $d 'DSC_4345.NEF'; Copy-Item -LiteralPath $Source -Destination $raw
$recipe=Join-Path $d 'NefKon Edits\DSC_4345.NEF.toml';$log=Join-Path $d 'editor-focus.txt'
function note($t){$t|Tee-Object -FilePath $log -Append}
function elements{$script:proc.Refresh();$r=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle);$r.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
function find($n){@(elements|Where-Object{$_.Current.Name-eq$n})[0]}
function matching($p){@(elements|Where-Object{$_.Current.Name-like$p})}
function until([scriptblock]$check,$label){
 $end=(Get-Date).AddSeconds(70);while((Get-Date)-lt$end){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 300};throw "Timeout: $label"
}
function click($n){$el=find $n;if(!$el){throw "Missing: $n"};$a=$null;if($el.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$a)){$a.Invoke()}
 elseif($el.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$a)){$a.Toggle()}else{throw "Cannot click $n"};Start-Sleep -Milliseconds 400}
function slider($n,$v){$el=@(elements|Where-Object{$_.Current.Name-eq$n-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Slider'})[0];if(!$el){throw "Missing slider $n"};$el.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue($v);Start-Sleep -Milliseconds 750}
$script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=auto "'+$raw+'"') -WindowStyle Hidden -PassThru
try{
 until {matching 'RAW 显影*'} 'real sensor preview'
 until {find '高级设定'} 'advanced section'
 click '100% 原尺寸';until {matching 'RAW 显影*原尺寸纹理*3712×5568*'} 'actual native portrait texture from sensor'
 click '适合窗口';until {(matching 'RAW 显影*').Count-gt0-and(matching 'RAW 显影*原尺寸纹理*').Count-eq0} 'return fit preview'
 note 'PASS: actual sensor 3712x5568 texture at 100% physical pixel viewer, returns to fit preview.'
 Start-Sleep -Milliseconds 700
 if(Test-Path $recipe){throw 'opening a photo must not silently create edits'}
 note 'PASS: zero-default controls do not create a sidecar on open.'
 click '焦点显示';until {matching '*已隐藏焦点显示*'} 'focus icon hides overlay'
 click '⚙';until {find '显示相机记录的对焦区域'} 'focus option in menu'
 if((find '显示相机记录的对焦区域').GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Current.ToggleState.ToString()-ne'Off'){throw 'focus toggle not shared'}
 click '⚙'
 click '焦点显示';until {matching '*已显示相机记录的焦点*'} 'focus icon shows overlay'
 click '参考网格';until {matching '*已显示参考网格*'} 'grid icon'
 click '直方图';until {matching '图上直方图'} 'histogram icon'
 note 'PASS: bottom focus switch shared with editor, grid and histogram really toggle.'
 click '直方图'
 slider '锐化' 1.5;slider '对比度' 25
 until { $s=Get-Content $recipe -Raw; $s-match 'sharpness = 0.5' -and $s-match 'contrast = 0.25' } 'advanced sliders saved actual values'
 slider '白电平' 20;slider '黑电平' -15
 until { $s=Get-Content $recipe -Raw; $s-match '-0.150000' -and $s-match '0.200000' } 'signed endpoints stored'
 click '启用独立优化';until {(Get-Content $recipe -Raw)-match 'disabled_groups = 1'} 'optimization independent bypass'
 $settings=Get-Content $recipe -Raw;if($settings-notmatch 'contrast = 0.25'){throw 'bypass discarded settings'}
 click '启用独立优化';until {(Get-Content $recipe -Raw)-match 'disabled_groups = 0'} 'optimization re-enabled'
 note 'PASS: signed black and white endpoints and independent non-destructive group switch.'
 click '旋转';until {(Get-Content $recipe -Raw)-match 'turns = 1'} 'portrait rotated'
 click '自定义色调曲线…';until {find '曲线中点'} 'curve popup'
 click '锚点数值编辑';slider '曲线点50%' 15
 until {(Get-Content $recipe -Raw)-match '0.15000000'} 'curve anchor persisted'
 note 'PASS: advanced slider/90-degree rotation and curve anchor persist.'
}finally{if(!$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)}}
$geometry=& $lab focus $raw recipe;note ($geometry -join [Environment]::NewLine)
if($LASTEXITCODE-ne0-or($geometry-join' ')-notmatch 'orientation=8 edit_turns=1'){throw 'wrong rotation geometry'}
$out=Join-Path $d 'rotated.tif';$icc=Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm'
& $lab render-recipe $raw $out $icc;if($LASTEXITCODE-ne0){throw 'render failed'}
$check=& $lab inspect $out;if($check-notmatch 'RGB16 5568x3712 orientation=NoTransforms'){throw "incorrect full rotation: $check"};note $check
if((Get-FileHash -LiteralPath $raw).Hash-ne(Get-FileHash -LiteralPath $Source).Hash){throw 'source changed'}
note 'PASS: real portrait NEF rotates to full landscape RGB16 without modifying source.'
"Test directory: $($d.FullName)"
