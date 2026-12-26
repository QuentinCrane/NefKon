[CmdletBinding()]
param([string]$Source=(Join-Path $PSScriptRoot '..\..\samples\DSC_4301.NEF'),[string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-editor-advanced'))
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$repo=Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$exe=(Resolve-Path (Join-Path $repo 'target\release\nefkon.exe')).Path
$lab=(Resolve-Path (Join-Path $repo 'target\release\nefkon-lab.exe')).Path
$d=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$raw=Join-Path $d 'DSC_4301.NEF'; Copy-Item -LiteralPath $Source -Destination $raw
$recipe=Join-Path $d 'NefKon Edits\DSC_4301.NEF.toml';$log=Join-Path $d 'editor-advanced.txt'
function note($t){$t|Tee-Object -FilePath $log -Append}
function elements{$script:proc.Refresh();$r=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle);$r.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
function find($n){@(elements|Where-Object{$_.Current.Name-eq$n})[0]}
function matching($p){@(elements|Where-Object{$_.Current.Name-like$p})}
function until([scriptblock]$check,$label){
 $end=(Get-Date).AddSeconds(70);while((Get-Date)-lt$end){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 300};throw "Timeout: $label"
}
function click($n){$el=find $n;if(!$el){throw "Missing: $n"};$a=$null;if($el.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$a)){$a.Invoke()}
 elseif($el.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$a)){$a.Toggle()}elseif($el.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$a)){$a.Select()}else{throw "Cannot click $n"};Start-Sleep -Milliseconds 400}
function slider($n,$v){$el=@(elements|Where-Object{$_.Current.Name-eq$n-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Slider'})[0];if(!$el){throw "Missing slider $n"};$el.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue($v);Start-Sleep -Milliseconds 750}
$script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=auto "'+$raw+'"') -WindowStyle Hidden -PassThru
try{
 until {matching 'RAW 显影*'} 'real RAW preview'
 click '高级设定'
 click '白平衡';click '白平衡预设';click '白炽灯（独立）'
 until {(Get-Content $recipe -Raw)-match 'wb_kelvin = 3000'} 'real WB preset saved'
 click '启用白平衡';until {(Get-Content $recipe -Raw)-match 'disabled_groups = 2'} 'WB bypass'
 click '启用白平衡';until {(Get-Content $recipe -Raw)-match 'disabled_groups = 0'} 'WB restored'
 click 'RGB / 分通道曲线';click '自由节点曲线';click '添加自由节点';slider '自由曲线输出' 70
 click '添加自由节点';slider '自由曲线输出' 30
 until { $s=Get-Content $recipe -Raw;$s-match 'count = 2' -and ($s-match '0.69' -or $s-match '0.700000') -and $s-match '0.300000' } 'two free nodes persisted'
 note 'PASS: real WB 3000K independent preset and bypass restoration; two editable nodes stored.'
 click '独立版本历史';until {find '独立版本名称'} 'named version input'
 $entry=@(elements|Where-Object{$_.Current.Name-eq'独立版本名称'-and$_.Current.ControlType.ProgrammaticName-eq'ControlType.Edit'})[0]
 $entry.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue('测试版本');Start-Sleep -Milliseconds 300
 click '保存当前为独立版本';until {Test-Path (Join-Path $d 'NefKon Versions\DSC_4301.NEF\测试版本.toml')} 'named version saved'
 slider 'EV' 1.;until {(Get-Content -Raw $recipe)-match 'ev = 1.0'} 'change after version'
 [void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)
 $script:proc=Start-Process -FilePath $exe -ArgumentList ('--engine=auto "'+$raw+'"') -WindowStyle Hidden -PassThru
 until {matching 'RAW 显影*+1.00 EV*'} 'reopened changed settings'
 click '高级设定';click '独立版本历史';until {find '应用版本 测试版本'} 'named version restored after restart'
 click '应用版本 测试版本';until {$s=Get-Content -Raw $recipe;$s-match 'ev = 0.0' -and $s-match 'wb_kelvin = 3000' -and $s-match 'count = 2'} 'named version applied'
 note 'PASS: independent named version survives restart and restores actual WB/free curves/exposure.'
}finally{if(!$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)}}
$icc=Join-Path $env:WINDIR 'System32\spool\drivers\color\sRGB Color Space Profile.icm'
$a=Join-Path $d 'baseline.tif';$b=Join-Path $d 'advanced.tif'
& $lab render $raw 0 $a $icc;if($LASTEXITCODE-ne0){throw 'baseline failed'}
& $lab render-recipe $raw $b $icc;if($LASTEXITCODE-ne0){throw 'recipe failed'}
$desc=& $lab inspect $b;if($desc-notmatch 'RGB16 5568x3712'){throw 'wrong full-size output'};note $desc
$diff=& $lab diagnose $a $b;note ($diff-join [Environment]::NewLine)
if((Get-FileHash $raw).Hash-ne(Get-FileHash $Source).Hash){throw 'source changed'}
note 'PASS: actual advanced independent full-size rendered result; source unchanged.'
Write-Output "Test directory: $($d.FullName)"
