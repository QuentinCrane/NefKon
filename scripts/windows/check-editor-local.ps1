[CmdletBinding()]
param([string]$Source=(Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF'),[string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-editor-local'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$exe=(Resolve-Path (Join-Path $repo 'target\release\nefkon.exe')).Path
$lab=(Resolve-Path (Join-Path $repo 'target\release\nefkon-lab.exe')).Path
$d=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$raw=Join-Path $d 'DSC_4301.NEF'; Copy-Item -LiteralPath $Source -Destination $raw
$recipe=Join-Path $d 'NefKon Edits\DSC_4301.NEF.toml';$log=Join-Path $d 'editor-local.txt'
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
 click '高级设定'
 click '动态 D-Lighting';slider '独立动态范围' 40
 click '降噪 / 锐化';slider '独立颗粒' 25;click '重新生成独立颗粒'
 click '润饰画笔 / 色彩控制点';click '添加中心控制点';slider '控制点曝光' 0.75;slider '控制点范围' 22
 until {$s=Get-Content $recipe -Raw;$s-match 'dynamic_tone = 0.4' -and $s-match 'grain = 0.25' -and $s-match 'grain_seed = 1' -and $s-match 'ev = 0.75' -and $s-match 'radius = 0.2'} 'local detail and dynamic recipe'
 click '启用独立局部调整';until {(Get-Content $recipe -Raw)-match 'disabled_groups = 32'} 'local bypass'
 click '启用独立局部调整';until {(Get-Content $recipe -Raw)-match 'disabled_groups = 0'} 'local enabled'
 click '裁剪';click '1:1';until {(Get-Content $recipe -Raw)-match '0.16'} 'actual crop ratio'
 click '启用裁剪';until {(Get-Content $recipe -Raw)-match 'disabled_groups = 16'} 'crop bypass preserves crop'
 click '负片转换';click '启用独立负片转换';until {(Get-Content $recipe -Raw)-match 'negative = true'} 'negative persisted'
 note 'PASS: real GUI dynamic range/grain seed/local control/crop ratio and non-destructive bypass/negative saved.'
}finally{if(!$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)}}
$icc=Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm'
$base=Join-Path $d 'base.tif';$a=Join-Path $d 'edited.tif';$b=Join-Path $d 'repeat.tif'
& $lab render $raw 0 $base $icc;if($LASTEXITCODE-ne0){throw 'baseline render failed'}
& $lab render-recipe $raw $a $icc;if($LASTEXITCODE-ne0){throw 'edited render failed'}
& $lab render-recipe $raw $b $icc;if($LASTEXITCODE-ne0){throw 'repeat render failed'}
$desc=& $lab inspect $a;if($desc-notmatch 'RGB16 5568x3712'){throw "wrong crop bypass size $desc"};note $desc
$repeat=& $lab compare $a $b;if($LASTEXITCODE-ne0){throw "grain must reproduce: $repeat"};note $repeat
$diff=& $lab diagnose $base $a;note ($diff-join [Environment]::NewLine)
if((Get-FileHash $raw).Hash-ne(Get-FileHash $Source).Hash){throw 'source changed'}
note 'PASS: actual independent full-size render with local/dynamic/negative/grain, deterministic repetition, source unchanged.'
Write-Output "Test directory: $($d.FullName)"
