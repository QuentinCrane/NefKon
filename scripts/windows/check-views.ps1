[CmdletBinding()]
param(
 [string]$ExePath=(Join-Path $PSScriptRoot '..\..\target\release\nefkon.exe'),
 [string]$Source=(Join-Path $PSScriptRoot '..\..\samples'),
 [string]$WorkRoot=(Join-Path ([System.IO.Path]::GetTempPath()) 'NefKon-view-check')
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$exe=(Resolve-Path -LiteralPath $ExePath).Path
$d=New-Item -ItemType Directory -Path (Join-Path $WorkRoot ([guid]::NewGuid().ToString('N')))
$names=@('DSC_4301.NEF','DSC_4333.NEF','DSC_4335.NEF','DSC_4345.NEF')
foreach($n in $names){Copy-Item -LiteralPath (Join-Path $Source $n) -Destination $d}
$raw=Join-Path $d 'DSC_4301.NEF';$log=Join-Path $d 'views.txt'
function note($t){$t|Tee-Object -FilePath $log -Append}
function elements{$script:proc.Refresh();$ar=[Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle);$ar.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)}
function find($n){@(elements|Where-Object {$_.Current.Name -eq $n})[0]}
function matching($pattern){@(elements|Where-Object {$_.Current.Name -like $pattern})}
function until([scriptblock]$check,$label){
 $end=(Get-Date).AddSeconds(100);while((Get-Date)-lt$end){try{if(& $check){return}}catch{};Start-Sleep -Milliseconds 300};throw "Timeout: $label"
}
function activate($e,$label){
 if(!$e){throw "Missing: $label"}
 $obj=$null
 if($e.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$obj)){$obj.Invoke()}
 elseif($e.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern,[ref]$obj)){$obj.Select()}
 elseif($e.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$obj)){$obj.Toggle()}
 else{throw "No supported activation pattern for $label / $($e.Current.ControlType.ProgrammaticName)"}
 Start-Sleep -Milliseconds 400
}
function click($n){activate (find $n) $n}
function clicked_match($pattern){activate ((matching $pattern)[0]) $pattern}
$settings=Join-Path $d 'settings'
$script:proc=Start-Process -FilePath $exe -ArgumentList ('--ui=classic --engine=auto --settings-dir "'+$settings+'" "'+$raw+'"') -WindowStyle Hidden -PassThru
try {
 until {matching 'RAW 显影*'} 'single preview'
 click '缩略图网格';until { (matching '照片 DSC_*').Count -ge 4 } 'thumbnail grid'
 note 'PASS: thumbnail grid real four-file gallery.'
 click '缩略图列表';until {matching '文件名*类型*评级*标签'} 'thumbnail list'
 note 'PASS: thumbnail list has columns.'
 click '图像查看器';until {matching 'RAW 显影*'} 'single'
 note 'PASS: single image viewer.'
 click '两张图像';until { (matching '*DSC_*.NEF*已就绪*').Count -ge 2 } 'two live panes'
 click '100% 原尺寸'
 until { (matching '*DSC_*.NEF*已就绪 100% 5568×3712*').Count -eq 2 } 'linked native pair'
 click '联动缩放';click '适合窗口'
 until { (matching '1*DSC_4301.NEF*已就绪*') -and !(matching '1*DSC_4301.NEF*100%*') -and (matching '2*DSC_4333.NEF*已就绪 100% 5568×3712*') } 'independent zoom'
 clicked_match '2*DSC_4333.NEF*已就绪*';click '信息';until {find 'DSC_4333.NEF'} 'second pane is active'
 until { matching '2*DSC_4333.NEF*已就绪 100% 5568×3712*' } 'native survives activation'
 click '联动缩放'
 until { (matching '*DSC_*.NEF*已就绪 100% 5568×3712*').Count -eq 2 } 'relink to active'
 note 'PASS: linked full-pixel pair, independent fit, native persists across activation and relink.'
 note 'PASS: two independently rendered RAW panes, second can become active.'
 click '四张图像';until { (matching '*DSC_*.NEF*已就绪*').Count -ge 4 } 'four live panes'
 until { (matching '*DSC_*.NEF*已就绪 100% 5568×3712*').Count -eq 3 -and (matching '*DSC_4345.NEF*已就绪 100% 3712×5568*') } 'four native panes with rotation'
 note 'PASS: three horizontal 5568x3712 and one vertical 3712x5568 native textures.'
 clicked_match '4*DSC_4301.NEF*已就绪*';until {find 'DSC_4301.NEF'} 'fourth pane active'
 # assign a different actual RAW into active fourth frame via the filmstrip
 click '照片 DSC_4335.NEF';until {matching '4*DSC_4335.NEF*已就绪 100% 5568×3712*'} 'independent fourth pane reassignment'
 click '适合窗口';until { (matching '*DSC_*.NEF*已就绪*').Count -eq 4 -and !(matching '*DSC_*.NEF*100%*') } 'fit all'
 note 'PASS: four panes and per-pane filmstrip assignment.'
 click '调整';click '高级设定';$s=@(elements|Where-Object{$_.Current.Name -eq 'EV' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Slider'})[0]
 $s.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue(0.51)
 until {matching 'RAW 显影*+0.51 EV*'} 'pre-existing active adjustment'
 click '调整前后';until { (matching '调整前*+0.51 EV*已就绪*').Count -ge 1 -and (matching '调整后*已就绪*').Count -ge 1 } 'before/after entered baseline'
 click '100% 原尺寸'
 until { (matching '调整前*+0.51 EV*已就绪 100% 5568×3712*') -and (matching '调整后*已就绪 100% 5568×3712*') } 'full-size before and after'
 $s=@(elements|Where-Object{$_.Current.Name -eq 'EV' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Slider'})[0]
 $s.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern).SetValue(1.0)
 until {matching 'RAW 显影*+1.00 EV*'} 'adjusted after view'
 until {matching '调整前*+0.51 EV*已就绪 100% 5568×3712*'} 'before retains entering baseline'
 click '显示无调整原始基准';until {matching '调整前*独立无编辑基准*已就绪*'} 'optional unadjusted baseline'
 click '显示无调整原始基准';until {matching '调整前*+0.51 EV*已就绪*'} 'restore entering baseline'
 note 'PASS: same RAW before/after, entering baseline remains +0.51 while after +1.00; original baseline toggles and restores.'
 click '全屏';until {find '退出全屏 Esc'} 'full frame mode';click '退出全屏 Esc';until {find '缩略图网格'} 'leave full frame'
 note 'PASS: full frame and return; normal workspace restored.'
 click '窗口(W)';click 'NefKon 现代工作区'
 until {find '搜索工具'} 'Studio mode'
 click '适合窗口';click '四张图像'
 until {(matching '*DSC_*.NEF*已就绪*').Count -eq 4} 'four Studio previews'
 click '100% 原尺寸';click '适合窗口';click '100% 原尺寸'
 until { (matching '*DSC_*.NEF*已就绪 100% 5568×3712*').Count -eq 3 -and (matching '*DSC_4345.NEF*已就绪 100% 3712×5568*') } 'latest Studio native requests win'
 click '适合窗口'
 until { (matching '*DSC_*.NEF*已就绪*').Count -eq 4 -and !(matching '*DSC_*.NEF*100%*') } 'Studio return to preview'
 note 'PASS: Studio native/fit/native during background rendering, latest four requests retained, fit restored.'
 foreach($n in $names){if((Get-FileHash -LiteralPath (Join-Path $d $n)).Hash-ne(Get-FileHash -LiteralPath (Join-Path $Source $n)).Hash){throw "Source changed: $n"}}
 note 'PASS: original RAW copies and source files unchanged.'
}finally{
 if(!$proc.HasExited){[void]$proc.CloseMainWindow();[void]$proc.WaitForExit(8000)}
 Write-Output "View test folder retained: $($d.FullName)"
}
